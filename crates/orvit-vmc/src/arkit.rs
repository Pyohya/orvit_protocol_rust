//! ARKit blendshape 52개. "PerfectSync" 이름 그대로 보낸다.

/// 기준 순서. 이 표의 인덱스를 blendshape id로 쓴다.
pub const ARKIT_52: [&str; 52] = [
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeLookDownLeft",
    "eyeLookDownRight",
    "eyeLookInLeft",
    "eyeLookInRight",
    "eyeLookOutLeft",
    "eyeLookOutRight",
    "eyeLookUpLeft",
    "eyeLookUpRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeWideLeft",
    "eyeWideRight",
    "jawForward",
    "jawLeft",
    "jawOpen",
    "jawRight",
    "mouthClose",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthFunnel",
    "mouthLeft",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthPucker",
    "mouthRight",
    "mouthRollLower",
    "mouthRollUpper",
    "mouthShrugLower",
    "mouthShrugUpper",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "noseSneerLeft",
    "noseSneerRight",
    "tongueOut",
];

pub const ARKIT_COUNT: usize = 52;

pub fn index_of(name: &str) -> Option<usize> {
    ARKIT_52.iter().position(|n| *n == name)
}

/// 좌우 반대쪽 인덱스 (미러링용). 가운데 shape는 자기 자신이고,
/// `mouthLeft`/`mouthRight`, `jawLeft`/`jawRight`도 서로 바뀐다.
pub fn mirrored_index(i: usize) -> usize {
    let name = ARKIT_52[i];
    let swapped = if let Some(stem) = name.strip_suffix("Left") {
        format!("{stem}Right")
    } else if let Some(stem) = name.strip_suffix("Right") {
        format!("{stem}Left")
    } else {
        return i;
    };
    index_of(&swapped).unwrap_or(i)
}

/// 페이스 트래커마다 제각각인 표기(`eyeBlink_L`, `EyeBlinkLeft`, `eye_blink_l`,
/// `eyeBlinkL`)를 ARKit 인덱스로 바꾼다.
pub fn resolve(raw: &str) -> Option<usize> {
    if let Some(i) = index_of(raw) {
        return Some(i);
    }
    if let Some(i) = ARKIT_52.iter().position(|n| n.eq_ignore_ascii_case(raw)) {
        return Some(i);
    }
    // 구분자 빼고 소문자로 맞춘 뒤, 끝의 l/r은 left/right로 늘려서 비교
    let mut key = String::with_capacity(raw.len() + 5);
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            key.push(c.to_ascii_lowercase());
        }
    }
    let candidates = [key.clone(), side_suffix(&key, "l", "left"), side_suffix(&key, "r", "right")];
    for cand in candidates.iter().filter(|s| !s.is_empty()) {
        if let Some(i) = ARKIT_52.iter().position(|n| n.eq_ignore_ascii_case(cand)) {
            return Some(i);
        }
    }
    None
}

fn side_suffix(key: &str, short: &str, long: &str) -> String {
    match key.strip_suffix(short) {
        Some(stem) if !stem.ends_with(long) => format!("{stem}{long}"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_common_spellings() {
        let blink = index_of("eyeBlinkLeft").unwrap();
        assert_eq!(resolve("eyeBlinkLeft"), Some(blink));
        assert_eq!(resolve("eyeBlink_L"), Some(blink));
        assert_eq!(resolve("EyeBlinkLeft"), Some(blink));
        assert_eq!(resolve("eye_blink_l"), Some(blink));
        assert_eq!(resolve("eyeBlinkL"), Some(blink));
        assert_eq!(resolve("mouthSmile_R"), index_of("mouthSmileRight"));
        assert_eq!(resolve("jawOpen"), index_of("jawOpen"));
        assert_eq!(resolve("cheekPuff"), index_of("cheekPuff"));
        assert_eq!(resolve("tongueOut"), index_of("tongueOut"));
        assert_eq!(resolve("trackingStatus"), None);
    }

    #[test]
    fn mirror_pairs() {
        for i in 0..ARKIT_COUNT {
            let m = mirrored_index(i);
            assert_eq!(mirrored_index(m), i);
        }
        assert_eq!(mirrored_index(index_of("mouthLeft").unwrap()), index_of("mouthRight").unwrap());
        assert_eq!(mirrored_index(index_of("jawOpen").unwrap()), index_of("jawOpen").unwrap());
    }
}
