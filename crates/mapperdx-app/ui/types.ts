export type SidebarSection = "project" | "library" | "diagnostics" | "tools" | "media";
export type BottomTab = "waveform" | "logs";
export type InspectorTab = "stats" | "muri";
export type SettingsTab = "general" | "player" | "audio" | "muri" | "export" | "about";

export type SkinPreset = "Dx" | "Sd";
export type JudgeLineStyle = "Default" | "SensorArea" | "Magical" | "Hidden";
export type CenterDisplayMode = "Off" | "Combo" | "Achievement" | "DxScore";
export type FireworkStyle = "Standard" | "Modern";
export type VideoCodec = "H264" | "H265" | "Vp9" | "Av1" | "Gif";
export type AccelPreference =
  | "AutoHardwareThenSoftware"
  | "HardwareOnly"
  | "SoftwareOnly";
export type FfmpegBackend = "Auto" | "Linked" | "Binary";

export interface PlayerConfig {
  note_speed: number;
  touch_speed: number;
  note_scale: number;
  layout_square_scale: number;
  background_brightness_inner: number;
  background_brightness_outer: number;
  skin_preset: SkinPreset;
  custom_skin_dir: string | null;
  judge_line_style: JudgeLineStyle;
  show_guide_arcs: boolean;
  show_touch_grid: boolean;
  show_muri_overlay: boolean;
  show_judge_text: boolean;
  show_slide_judge: boolean;
  center_display: CenterDisplayMode;
  firework_style: FireworkStyle;
  legacy_star_order: boolean;
  slide_shrink_animation: boolean;
  enable_alpha_effects: boolean;
}

export interface AudioSettings {
  bgm_volume: number;
  sfx_volume: number;
  offset_ms: number;
  playback_rate: number;
  muted: boolean;
}

export interface MuriConfig {
  static_tap_on_slide_ms: number;
  tap_on_slide_warning_ms: number;
  slide_head_tap_ms: number;
  overlap_threshold_ms: number;
  hand_radius_px: number;
  hand_cluster_max_px: number;
  hand_radius_wifi_px: number;
  release_delay_sec: number;
  slide_leading_sec: number;
  slide_critical_sec: number;
  wifi_need_c: boolean;
  enable_dynamic: boolean;
}

export interface VideoExportConfig {
  width: number;
  height: number;
  fps: number;
  codec: VideoCodec;
  accel: AccelPreference;
  render_backend: string;
  crf: number;
  bitrate_kbps: number | null;
  start_sec: number;
  end_sec: number | null;
  bgm_volume: number;
  sfx_volume: number;
  hw_decode_pv: boolean;
  pv_video_path: string | null;
  bg_image_path: string | null;
  output_path: string;
  ffmpeg_backend: FfmpegBackend;
  ffmpeg_bin: string;
}

export interface AppSettings {
  theme_id: "dark" | "light";
  locale: "zh-CN" | "en-US";
  enable_alpha_syntax: boolean;
  auto_muri_analysis: boolean;
  editor_font_size: number;
  editor_soft_wrap: boolean;
  swap_layout: boolean;
  library_dir: string | null;
  recent_paths: string[];
  custom_sfx_dir: string | null;
  player: PlayerConfig;
  audio: AudioSettings;
  muri: MuriConfig;
  export: VideoExportConfig;
}

export interface DifficultySummary {
  slot: number;
  label: string;
  level: string;
  designer: string;
  hasChart: boolean;
}

export interface ChartMetadata {
  title: string;
  artist: string;
  designer: string;
  wholeBpm: string;
  firstOffsetSec: string;
  activeLevel: string;
  activeDesigner: string;
}

export interface DensityBucket {
  time_sec: number;
  tap: number;
  hold: number;
  slide: number;
  touch: number;
  break_notes: number;
  total: number;
}

export interface ChartStats {
  total_notes: number;
  tap_count: number;
  hold_count: number;
  slide_count: number;
  touch_count: number;
  touch_hold_count: number;
  break_count: number;
  ex_count: number;
  max_dx_score: number;
  duration_sec: number;
  avg_nps: number;
  peak_nps: number;
  min_bpm?: number;
  max_bpm?: number;
  density_buckets: DensityBucket[];
}

export interface DiagnosticItem {
  line: number;
  col: number;
  len: number;
  timeSec: number;
  severity: "error" | "warning" | "info";
  source: "simai" | "muri";
  message: string;
}

export interface MuriItem {
  timeSec: number;
  line: number;
  col: number;
  level: "muri" | "warning";
  kind: "overlap" | "tapOnSlide" | "slideHeadTap" | "slideTooFast" | "multiTouch";
  detail: string;
}

export interface MuriSummary {
  muriCount: number;
  warningCount: number;
  overlap: number;
  tapOnSlide: number;
  slideHeadTap: number;
  slideTooFast: number;
  multiTouch: number;
}

export interface MuriReport {
  summary: MuriSummary;
  items: MuriItem[];
}

export interface BookmarkItem {
  title: string;
  line: number;
  timeSec: number;
}

export interface TimelineMeta {
  bpmPoints: [number, number][];
  noteTicks: [number, number][];
  followSpans?: [number, number, number, number, number][];
  firstOffsetSec: number;
}

export interface WaveformData {
  durationSec: number;
  peaks: [number, number, number][];
}

export interface LibraryItem {
  path: string;
  folder: string;
  title: string;
  artist: string;
  bpm: string;
  levels: string[];
  hasAudio: boolean;
  hasCover: boolean;
}

export interface ChartSnapshot {
  activeDifficulty: number;
  difficulties: DifficultySummary[];
  metadata: ChartMetadata;
  stats: ChartStats;
  diagnostics: DiagnosticItem[];
  muri: MuriReport;
  bookmarks: BookmarkItem[];
  timeline: TimelineMeta;
  durationSec: number;
  dirty: boolean;
}

export interface LogEntry {
  id: number;
  level: "info" | "warn" | "error";
  tag: string;
  message: string;
}

export interface DetectedEncoder {
  ffmpeg_name: string;
  is_hardware: boolean;
  backend_label: string;
}

export interface EncoderProbe {
  ffmpeg_available: boolean;
  linked_available?: boolean;
  binary_available?: boolean;
  backend?: string;
  hwaccels: string[];
  encoders: DetectedEncoder[];
}

export type ExportStatus =
  | { state: "idle" }
  | {
      state: "running";
      rendered: number;
      total: number;
      fps: number;
      stage: string;
      encoder: string;
    }
  | {
      state: "done";
      outputPath: string;
      elapsedSec: number;
      encoder: string;
      hw: boolean;
    }
  | { state: "failed"; message: string };

export interface InitPayload {
  settings: AppSettings;
  chartText: string;
  snapshot: ChartSnapshot;
  waveform: WaveformData | null;
  playheadSec: number;
  isPlaying: boolean;
  loopRange: [number, number] | null;
  maidataPath: string | null;
  bgmPath: string | null;
  coverPath: string | null;
  encoderProbe: EncoderProbe;
  exportStatus: ExportStatus;
  logs: LogEntry[];
}
