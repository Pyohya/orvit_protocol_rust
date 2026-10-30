//! Face tracking: FaceMotion3D / iFacialMocap packet parsing and blendshape filtering.
//!
//! Packet format (UTF-8 text, one datagram per frame):
//! `mouthSmile_L&45|eyeBlink_R&2.5|...|=head#rx,ry,rz,px,py,pz|...`
//! FaceMotion3D separates name and value with `&`; iFacialMocap uses `-` and integers.
//! Values are percentages on both apps, but some forks send 0..1, so the scale is detected
//! per stream. Everything after the first `=`-prefixed element is head/eye pose.

use std::time::Instant;

use orvit_vmc::arkit::{self, ARKIT_COUNT};

use crate::config::FaceProcessing;
use crate::frame::FaceFrame;

/// Values above this can only come from a 0..100 stream.
const PERCENT_THRESHOLD: f32 = 1.5;
/// Both apps send percentages; anything far outside 0..100 is a broken number.
const MAX_VALUE: f32 = 150.0;

/// Raw blendshape values from one packet, indexed by ARKit slot. `NaN` = not present.
#[derive(Debug, Clone, Copy)]
pub struct ParsedFace {
    pub values: [f32; ARKIT_COUNT],
    pub count: usize,
    pub max_abs: f32,
    /// The packet used iFacialMocap's integer `name-value` form.
    pub integer_dash: bool,
    /// Entries that are not `name&value` / `name-value` or carry an impossible value.
    pub malformed: usize,
}

/// Parses one packet. Unknown names are ignored; duplicates keep the larger value.
pub fn parse_packet(text: &str) -> ParsedFace {
    let mut out =
        ParsedFace { values: [f32::NAN; ARKIT_COUNT], count: 0, max_abs: 0.0, integer_dash: false, malformed: 0 };
    for part in text.split('|') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part.starts_with('=') {
            break;
        }
        let Some((name, value, dash)) = split_entry(part) else {
            out.malformed += 1;
            continue;
        };
        if name == "trackingStatus" || name == "timestamp" {
            continue;
        }
        if name.is_empty() || value.abs() > MAX_VALUE {
            out.malformed += 1;
            continue;
        }
        let Some(slot) = arkit::resolve(name) else { continue };
        if dash {
            out.integer_dash = true;
        }
        let prev = out.values[slot];
        if prev.is_nan() {
            out.count += 1;
            out.values[slot] = value;
        } else if value > prev {
            out.values[slot] = value;
        }
        out.max_abs = out.max_abs.max(value.abs());
    }
    out
}

fn split_entry(part: &str) -> Option<(&str, f32, bool)> {
    if let Some(i) = part.find('&').filter(|&i| i > 0) {
        let v: f32 = part[i + 1..].trim().parse().ok()?;
        return v.is_finite().then(|| (part[..i].trim(), v, false));
    }
    if let Some(i) = part.find('=').filter(|&i| i > 0) {
        let v: f32 = part[i + 1..].trim().parse().ok()?;
        return v.is_finite().then(|| (part[..i].trim(), v, false));
    }
    // name-value, and the value can be negative (name--3): split at the last dash before a number
    let bytes = part.as_bytes();
    for i in (1..bytes.len()).rev() {
        if bytes[i] == b'-' {
            let tail = &part[i + 1..];
            if tail.is_empty() {
                continue;
            }
            let (num, name_end) = if i >= 2 && bytes[i - 1] == b'-' { (&part[i..], i - 1) } else { (tail, i) };
            if let Ok(v) = num.trim().parse::<f32>()
                && v.is_finite()
            {
                return Some((part[..name_end].trim(), v, true));
            }
        }
    }
    None
}

/// One Euro filter (Casiez et al. 2012) for a scalar signal.
#[derive(Debug, Clone, Copy)]
pub struct OneEuro {
    pub min_cutoff: f32,
    pub beta: f32,
    pub d_cutoff: f32,
    prev: Option<(f32, f32)>,
}

impl OneEuro {
    pub fn new(min_cutoff: f32, beta: f32, d_cutoff: f32) -> Self {
        Self { min_cutoff, beta, d_cutoff, prev: None }
    }

    #[inline]
    fn alpha(cutoff: f32, dt: f32) -> f32 {
        let tau = 1.0 / (2.0 * std::f32::consts::PI * cutoff);
        1.0 / (1.0 + tau / dt)
    }

    pub fn reset(&mut self) {
        self.prev = None;
    }

    /// `dt` in seconds.
    pub fn filter(&mut self, x: f32, dt: f32) -> f32 {
        let dt = if dt > 0.0 && dt < 1.0 { dt } else { 1.0 / 60.0 };
        match self.prev {
            None => {
                self.prev = Some((x, 0.0));
                x
            }
            Some((px, pdx)) => {
                let dx = (x - px) / dt;
                let edx = pdx + Self::alpha(self.d_cutoff, dt) * (dx - pdx);
                let cutoff = self.min_cutoff + self.beta * edx.abs();
                let fx = px + Self::alpha(cutoff, dt) * (x - px);
                self.prev = Some((fx, edx));
                fx
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scale {
    Unknown,
    Normalized,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Mouth,
    Brow,
    Eye,
    Other,
}

fn region(slot: usize) -> Region {
    let n = arkit::ARKIT_52[slot];
    if n.starts_with("mouth") || n.starts_with("jaw") || n.starts_with("tongue") || n == "cheekPuff" {
        Region::Mouth
    } else if n.starts_with("brow") {
        Region::Brow
    } else if n.starts_with("eye") || n.starts_with("cheekSquint") {
        Region::Eye
    } else {
        Region::Other
    }
}

/// Why a packet was not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    /// No blendshape in it.
    Empty,
    /// Garbled entries.
    Malformed,
    /// Fewer blendshapes than this sender always sends: cut off or mangled.
    Short,
}

/// Per-device filter state.
pub struct FaceProcessor {
    cfg: FaceProcessing,
    filters: [OneEuro; ARKIT_COUNT],
    last: [f32; ARKIT_COUNT],
    seen: [bool; ARKIT_COUNT],
    last_at: Option<Instant>,
    scale: Scale,
    observe_since: Option<Instant>,
    /// Blendshapes per packet so far (the most seen). 0 = not known yet.
    layout: usize,
    /// Running share of short packets. A sender whose count really varies stops being
    /// held to `layout`.
    short_share: f32,
    variable: bool,
}

impl FaceProcessor {
    pub fn new(cfg: FaceProcessing) -> Self {
        let f = Self::make_filter(&cfg);
        Self {
            cfg,
            filters: [f; ARKIT_COUNT],
            last: [0.0; ARKIT_COUNT],
            seen: [false; ARKIT_COUNT],
            last_at: None,
            scale: Scale::Unknown,
            observe_since: None,
            layout: 0,
            short_share: 0.0,
            variable: false,
        }
    }

    fn make_filter(cfg: &FaceProcessing) -> OneEuro {
        let k = cfg.smoothing_factor.clamp(0.0, 1.0);
        OneEuro::new(3.0 - 2.5 * k, 0.1 + 0.4 * k, 1.0)
    }

    pub fn set_config(&mut self, cfg: FaceProcessing) {
        if cfg.smoothing_factor != self.cfg.smoothing_factor {
            let f = Self::make_filter(&cfg);
            for filt in &mut self.filters {
                filt.min_cutoff = f.min_cutoff;
                filt.beta = f.beta;
            }
        }
        self.cfg = cfg;
    }

    pub fn is_percent(&self) -> bool {
        self.scale == Scale::Percent
    }

    /// Checks a packet before [`FaceProcessor::process`]. A broken packet used as a frame
    /// makes every blendshape it lacks drop for that frame, which shows as a flicker.
    pub fn admit(&mut self, parsed: &ParsedFace) -> Result<(), Rejected> {
        if parsed.malformed > 0 {
            return Err(Rejected::Malformed);
        }
        if parsed.count == 0 {
            return Err(Rejected::Empty);
        }
        let short = parsed.count < self.layout;
        self.short_share += 0.05 * ((short as u8 as f32) - self.short_share);
        if short && !self.variable {
            // corrupt packets are rare; this many short ones means the sender changed
            if self.short_share < 0.2 {
                return Err(Rejected::Short);
            }
            self.variable = true;
        }
        self.layout = self.layout.max(parsed.count);
        Ok(())
    }

    /// Filters one parsed packet into an output frame.
    pub fn process(&mut self, parsed: &ParsedFace, now: Instant) -> FaceFrame {
        // Scale detection. Percent is terminal: a 0..1 stream can never exceed 1.5.
        if self.scale != Scale::Percent {
            if parsed.integer_dash || parsed.max_abs > PERCENT_THRESHOLD {
                self.scale = Scale::Percent;
            } else if self.scale == Scale::Unknown && parsed.count > 0 {
                let since = *self.observe_since.get_or_insert(now);
                if now.duration_since(since).as_millis() >= 500 {
                    self.scale = Scale::Normalized;
                }
            }
        }
        let div = if self.scale == Scale::Percent { 100.0 } else { 1.0 };
        let dt = self.last_at.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(1.0 / 60.0);
        self.last_at = Some(now);

        let mut frame = FaceFrame::default();
        for slot in 0..ARKIT_COUNT {
            let raw = parsed.values[slot];
            let input = if raw.is_nan() {
                if !self.cfg.send_all || !self.seen[slot] {
                    frame.values[slot] = 0.0;
                    continue;
                }
                // Missing this packet: decay towards zero instead of freezing.
                self.last[slot] * 0.95
            } else {
                self.seen[slot] = true;
                let mut v = raw / div;
                if self.cfg.clamp01 {
                    v = v.clamp(0.0, 1.0);
                }
                v
            };
            frame.values[slot] = self.shape(slot, input, dt);
        }
        frame
    }

    fn shape(&mut self, slot: usize, mut v: f32, dt: f32) -> f32 {
        if self.cfg.smoothing {
            v = self.filters[slot].filter(v, dt);
        }
        if self.cfg.spike_clamp {
            let prev = self.last[slot];
            let d = self.cfg.max_delta_per_frame.max(0.0);
            v = v.clamp(prev - d, prev + d);
        }
        let dz = match region(slot) {
            Region::Mouth => self.cfg.mouth_deadzone,
            Region::Brow => self.cfg.brow_deadzone,
            Region::Eye => self.cfg.eye_deadzone,
            Region::Other => self.cfg.deadzone,
        };
        if v.abs() < dz {
            v = 0.0;
        }
        v = v.clamp(0.0, 1.0);
        self.last[slot] = v;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn idx(n: &str) -> usize {
        arkit::index_of(n).unwrap()
    }

    #[test]
    fn parses_facemotion3d() {
        let p = parse_packet("mouthSmile_L&45|eyeBlink_R&2.5|trackingStatus&1|=head#1,2,3,4,5,6|jawOpen&99");
        assert_eq!(p.count, 2);
        assert_eq!(p.values[idx("mouthSmileLeft")], 45.0);
        assert_eq!(p.values[idx("eyeBlinkRight")], 2.5);
        assert!(p.values[idx("jawOpen")].is_nan(), "data after '=' is pose");
        assert!(!p.integer_dash);
    }

    #[test]
    fn parses_ifacialmocap_dashes() {
        let p = parse_packet("mouthSmile_R-30|browInnerUp-0|cheekPuff--3|=head#0,0,0,0,0,0|");
        assert_eq!(p.values[idx("mouthSmileRight")], 30.0);
        assert_eq!(p.values[idx("browInnerUp")], 0.0);
        assert_eq!(p.values[idx("cheekPuff")], -3.0);
        assert!(p.integer_dash);
    }

    #[test]
    fn garbage_is_ignored() {
        let p = parse_packet("||&|abc|-|=|noise&x|eyeBlink_L&");
        assert_eq!(p.count, 0);
    }

    fn raw_cfg() -> FaceProcessing {
        FaceProcessing {
            smoothing: false,
            spike_clamp: false,
            deadzone: 0.0,
            mouth_deadzone: 0.0,
            brow_deadzone: 0.0,
            eye_deadzone: 0.0,
            ..FaceProcessing::default()
        }
    }

    #[test]
    fn percent_scale_is_detected() {
        let mut fp = FaceProcessor::new(raw_cfg());
        let t = Instant::now();
        let f = fp.process(&parse_packet("jawOpen&50"), t);
        assert!((f.values[idx("jawOpen")] - 0.5).abs() < 1e-6);
        assert!(fp.is_percent());
    }

    #[test]
    fn normalized_stream_is_kept() {
        let mut fp = FaceProcessor::new(raw_cfg());
        let t = Instant::now();
        let f = fp.process(&parse_packet("jawOpen&0.5"), t);
        assert!((f.values[idx("jawOpen")] - 0.5).abs() < 1e-6);
        // Later >1.5 values still flip to percent.
        let f = fp.process(&parse_packet("jawOpen&80"), t + Duration::from_secs(2));
        assert!((f.values[idx("jawOpen")] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn deadzone_and_spike_clamp() {
        let cfg = FaceProcessing { smoothing: false, ..FaceProcessing::default() };
        let mut fp = FaceProcessor::new(cfg);
        let t = Instant::now();
        let f = fp.process(&parse_packet("jawOpen&2"), t);
        assert_eq!(f.values[idx("jawOpen")], 0.0, "2% is inside the mouth deadzone");
        let f = fp.process(&parse_packet("jawOpen&100"), t + Duration::from_millis(16));
        assert!((f.values[idx("jawOpen")] - 0.2).abs() < 1e-6, "limited to +0.2 per frame");
    }

    #[test]
    fn missing_values_decay() {
        let mut fp = FaceProcessor::new(raw_cfg());
        let t = Instant::now();
        fp.process(&parse_packet("jawOpen&100"), t);
        let f = fp.process(&parse_packet("eyeBlink_L&0"), t + Duration::from_millis(16));
        assert!((f.values[idx("jawOpen")] - 0.95).abs() < 1e-6);
    }

    /// All 52 at `v` percent, FaceMotion3D style.
    fn full_packet(v: u32) -> String {
        let mut s: String = arkit::ARKIT_52.iter().map(|n| format!("{n}&{v}|")).collect();
        s.push_str("=head#1,2,3,4,5,6|");
        s
    }

    #[test]
    fn broken_packets_are_rejected() {
        let mut fp = FaceProcessor::new(raw_cfg());
        assert_eq!(fp.admit(&parse_packet(&full_packet(50))), Ok(()));
        assert_eq!(fp.admit(&parse_packet("jawOpen&4x|mouthClose&10")), Err(Rejected::Malformed));
        assert_eq!(fp.admit(&parse_packet("jawOpen&4500")), Err(Rejected::Malformed));
        assert_eq!(fp.admit(&parse_packet("jawOpen&NaN")), Err(Rejected::Malformed));
        assert_eq!(fp.admit(&parse_packet("||")), Err(Rejected::Empty));
        // cut off at an entry boundary: every entry is fine, half of them are missing
        let full = full_packet(50);
        let cut = &full[..full.len() / 2];
        let cut = &cut[..cut.rfind('|').unwrap()];
        assert_eq!(fp.admit(&parse_packet(cut)), Err(Rejected::Short));
        assert_eq!(fp.admit(&parse_packet(&full_packet(50))), Ok(()));
    }

    /// The bug: a cut-off packet used as a frame dropped every missing blendshape by 5 %.
    #[test]
    fn a_broken_packet_does_not_flicker() {
        let mut fp = FaceProcessor::new(raw_cfg());
        let t = Instant::now();
        let full = parse_packet(&full_packet(50));
        fp.admit(&full).unwrap();
        fp.process(&full, t);
        let cut = parse_packet("jawOpen&50|mouthClose&50");
        assert!(fp.admit(&cut).is_err());
        let f = fp.process(&full, t + Duration::from_millis(16));
        assert!(f.values.iter().all(|v| (v - 0.5).abs() < 1e-6));
        // what used to happen
        let f = fp.process(&cut, t + Duration::from_millis(32));
        assert!((f.values[idx("eyeBlinkLeft")] - 0.475).abs() < 1e-6);
    }

    #[test]
    fn a_sender_that_changes_its_set_is_followed() {
        let mut fp = FaceProcessor::new(raw_cfg());
        fp.admit(&parse_packet(&full_packet(10))).unwrap();
        let fewer = "jawOpen&10|eyeBlink_L&10|eyeBlink_R&10";
        let dropped = (0..20).filter(|_| fp.admit(&parse_packet(fewer)).is_err()).count();
        assert!((1..=6).contains(&dropped), "{dropped} dropped");
        assert_eq!(fp.admit(&parse_packet(fewer)), Ok(()));
    }

    #[test]
    fn one_euro_converges() {
        let mut f = OneEuro::new(1.0, 0.0, 1.0);
        let mut v = 0.0;
        for _ in 0..600 {
            v = f.filter(1.0, 1.0 / 60.0);
        }
        assert!((v - 1.0).abs() < 1e-3);
    }
}
