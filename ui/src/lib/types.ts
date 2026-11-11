// Shapes of what the Rust side sends and accepts (see crates/orvit-app/src/gui/dto.rs and
// orvit-core's config.rs). Settings and Scene round-trip as the same JSON the app saves.

export type Backend = "chingmu" | "optitrack" | "vicon" | "vmc_in";

export const BACKEND_LABEL: Record<Backend, string> = {
  chingmu: "ChingMu",
  optitrack: "OptiTrack",
  vicon: "Vicon",
  vmc_in: "VMC 입력",
};

export interface OutputTarget {
  host?: string | null;
  port: number;
}

export interface BodySource {
  backend: Backend;
  id: number;
  name?: string;
}

export interface Actor {
  id: number;
  name: string;
  enabled: boolean;
  body: BodySource | null;
  face: number | null;
  fingers: number | null;
  fingers_left: number | null;
  fingers_right: number | null;
  finger_model: string;
  finger_amplify: number;
  thumb_amplify: number | null;
  face_amplify: number;
  outputs: OutputTarget[];
  [k: string]: unknown;
}

export interface Scene {
  version: number;
  name: string;
  actors: Actor[];
  [k: string]: unknown;
}

export interface Goldilocks {
  enabled: boolean;
  mode: "auto" | "manual";
  auto_left_arm: boolean;
  auto_right_arm: boolean;
  near_cm: number;
  far_cm: number;
  hysteresis_cm: number;
  smooth_speed: number;
  manual_left: number;
  manual_right: number;
  cross_human: boolean;
  snap_enabled: boolean;
  snap_enter_cm: number;
  snap_exit_cm: number;
  snap_strength: number;
}

export interface FaceDevice {
  id: number;
  ip: string;
  alias: string;
  app: "facemotion3d" | "ifacialmocap" | "passive";
  control_port: number;
  enabled: boolean;
}

export interface Settings {
  version: number;
  output: {
    target_host: string;
    max_datagram: number;
    send_status: boolean;
    send_root: boolean;
    mirror: boolean;
    max_body_rate: number;
    max_face_rate: number;
  };
  chingmu: {
    enabled: boolean;
    server: "cm_avatar" | "cm_tracker";
    server_ip: string;
    port: number;
    skeleton_port: number;
    fps: number;
    dll_path: string;
    local_scale: number | null;
    discover_max_human: number;
    fingers: boolean;
    dll_log: boolean;
    goldilocks: Goldilocks;
  };
  optitrack: {
    enabled: boolean;
    server_ip: string;
    local_ip: string;
    command_port: number;
    data_port: number;
    multicast: boolean;
    multicast_group: string;
    fingers: boolean;
  };
  vicon: {
    enabled: boolean;
    server_ip: string;
    port: number;
    dll_dir: string;
    stream_mode: "client_pull" | "client_pull_pre_fetch" | "server_push";
    subject_filter: string;
    fingers: boolean;
  };
  vmc_in: { enabled: boolean; listeners: { id: number; name: string; port: number }[] };
  face: {
    enabled: boolean;
    listen_port: number;
    devices: FaceDevice[];
    processing: {
      smoothing: boolean;
      smoothing_factor: number;
      spike_clamp: boolean;
      max_delta_per_frame: number;
      deadzone: number;
      mouth_deadzone: number;
      brow_deadzone: number;
      eye_deadzone: number;
      clamp01: boolean;
      send_all: boolean;
    };
  };
  fingers: { enabled: boolean; listen_port: number; default_model: string };
  props: {
    enabled: boolean;
    outputs: OutputTarget[];
    props: { id: number; name: string; source: { backend: Backend; id: number } | null; enabled: boolean }[];
  };
  vrchat: { enabled: boolean; host: string; port: number; actor: number | null };
  recording: { dir: string; fps: number };
  api: { enabled: boolean; port: number };
  update: { auto_check: boolean; feed_url: string };
  [k: string]: unknown;
}

/// 로컬 HTTP API 상태 (api_status)
export interface ApiStatus {
  enabled: boolean;
  port: number;
  running: boolean;
  url: string | null;
  error: string | null;
  token_file: string;
}

// 업데이트 확인 (update_status)
export interface Release {
  version: string;
  url: string;
  notes: string;
  published_at: string | null;
  download_url: string | null;
}

export interface UpdateStatus {
  current: string;
  latest: Release | null;
  available: boolean;
  skipped: boolean;
  checked_at: number | null;
  checking: boolean;
  error: string | null;
}

// MCP 클라이언트 (agents_list)
export interface AgentClient {
  id: string;
  name: string;
  installed: boolean;
  connected: boolean;
  outdated: boolean;
  config_path: string | null;
  snippet: string;
  restart_hint: string;
  error: string | null;
}

export interface CliPathStatus {
  dir: string;
  installed: boolean;
  shadowed_by: string | null;
}

/// 계정과 이 PC의 라이선스 (crates/orvit-app/src/account/mod.rs의 Status)
export interface Account {
  email: string | null;
  /** 로그아웃한 뒤에도 로그인 칸에 채워 둘 이메일 */
  last_email: string | null;
  signed_in_at: number;
  /** 지금 씬을 열 수 있다 (서버에 닿지 않아도 받아 둔 임대가 유효하면 true) */
  licensed: boolean;
  license: License | null;
  /** 이 PC의 등록 id */
  activation_id: string | null;
  /** 오프라인으로 이때까지 쓸 수 있다 */
  valid_until: number | null;
  checked_at: number;
  /** 마지막 확인이 서버에 닿지 않았으면 그 이유 */
  offline: string | null;
  /** 라이선스를 더 쓸 수 없게 된 이유 */
  problem: string | null;
  machine_name: string;
  /** 홈페이지 (비밀번호 찾기, 웹 계정 화면) */
  site: string;
  /** 가입 확인 코드를 기다리는 이메일. 있으면 로그인 창이 코드 칸을 띄운다 */
  verify_email: string | null;
}

export interface License {
  id: string;
  /** ****-****-****-ABCD */
  key_hint: string;
  plan: string;
  seats: number;
  status: "active" | "suspended" | "revoked";
  expires_at: number | null;
  activations: Activation[];
}

export interface Activation {
  id: string;
  machine_name: string;
  activated_at: number;
  last_seen_at: number;
  this_machine: boolean;
}

export interface SceneSummary {
  name: string;
  actors: string[];
  ports: number[];
  modified: number | null;
  error: string | null;
}

export interface Issue {
  actor: number | null;
  message: string;
}

export interface Workspace {
  scene_name: string | null;
  settings: Settings;
  scene: Scene;
  issues: Issue[];
  recordings_dir: string;
}

export type LinkState = "stopped" | "connecting" | "connected" | "retrying" | "error";

export interface Discovered {
  id: number;
  name: string;
  detail: string;
}

export interface Skeleton {
  /** bone: `to` 쪽 본의 HumanBodyBones 번호 */
  segments: { from: [number, number, number]; to: [number, number, number]; finger: boolean; bone?: number }[];
  joints: [number, number, number][];
  head: [number, number, number] | null;
  hips: [number, number, number] | null;
}

export interface ActorTelemetry {
  id: number;
  name: string;
  enabled: boolean;
  body_hz: number;
  face_hz: number;
  hand_hz: [number, number];
  body_age_ms: number | null;
  frames_sent: number;
  targets: string[];
  /** 재생 중인 테이크가 이 액터 출력으로 나가는 중 */
  on_playback: boolean;
  skeleton: Skeleton | null;
}

export interface PlayerStatus {
  take: string;
  path: string;
  playing: boolean;
  finished: boolean;
  position_ms: number;
  start_ms: number;
  end_ms: number;
  speed: number;
  looping: boolean;
  loop_range: [number, number] | null;
  tracks: { name: string; performer_id: number; frames: number; targets: string[]; muted: boolean; error: string | null }[];
}

export interface Telemetry {
  sources: Record<string, { state: LinkState; error: string | null; detail: string }>;
  discovered: { kind: "subjects" | "props" | "face" | "gloves"; backend: Backend | null; items: Discovered[] }[];
  actors: ActorTelemetry[];
  gloves: { performer: number; left: boolean; name: string; battery: number | null; hz: number }[];
  props: { name: string; tracked: boolean; pos: [number, number, number]; hz: number }[];
  datagrams: number;
  pps: number;
  send_errors: number;
  last_send_error: string | null;
  output_paused: boolean;
  playback_active: boolean;
  recording: { active: boolean; take: string; elapsed_s: number; frames: number; actors: number[]; last_error: string | null };
  face_hz: Record<string, number>;
  subject_hz: { backend: Backend; id: number; hz: number }[];
  player: PlayerStatus | null;
}

export interface LogLine {
  seq: number;
  at: number;
  level: "error" | "warn" | "info" | "debug" | "trace";
  target: string;
  message: string;
}

export interface Take {
  path: string;
  name: string;
  kind: "multi" | "single" | "recovered";
  modified: number | null;
  tracks: string[];
  duration_ms: number;
}

export interface Saved {
  folder: string;
  files: number;
  errors: string[];
}

export interface MonitorStats {
  port: number;
  error: string | null;
  datagrams: number;
  bytes: number;
  max_datagram: number;
  malformed: number;
  pps: number;
  frame_gap_ms: number;
  frame_gap_max_ms: number;
  stutters: number;
  bones: Record<string, [number, number[]]>;
  blends: Record<string, number>;
  trackers: Record<string, [number, number, number]>;
  addresses: Record<string, number>;
  last_packet_ms: number | null;
  packets: { t: number; from: string; size: number; messages: number; first: string }[];
}

export type StepMode = "off" | { every: number } | "two_three" | "three_four";

export interface Fx {
  step: StepMode;
  smooth: boolean;
  smooth_window: number;
  smooth_strength: number;
  denoise: boolean;
  denoise_min_cutoff: number;
  denoise_beta: number;
  denoise_first: boolean;
}

export type PlayerCmd =
  | { cmd: "play" }
  | { cmd: "pause" }
  | { cmd: "seek"; ms: number }
  | { cmd: "speed"; speed: number }
  | { cmd: "loop"; on: boolean }
  | { cmd: "loop_range"; range: [number, number] | null }
  | { cmd: "fx"; fx: Fx }
  | { cmd: "mute"; track: number; muted: boolean };

export interface CurveSeries {
  id: string;
  min: (number | null)[];
  max: (number | null)[];
}

/// take_curves 결과. i번째 버킷은 start_ms + i * bucket_ms부터
export interface Curves {
  track: string;
  frames: number;
  start_ms: number;
  end_ms: number;
  bucket_ms: number;
  bones: string[];
  blendshapes: string[];
  fingers: string[];
  props: string[];
  series: CurveSeries[];
}
