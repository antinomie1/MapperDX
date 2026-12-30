import { batch, computed, host, platform, signal } from "nsh";
import { FileDialog } from "nsh/desktop";

export const isWeb = platform.os === "web";
import { applyLocale, initI18n } from "./i18n";
import { applyAppTheme } from "./theme";
import type {
  AppSettings,
  BookmarkItem,
  BottomTab,
  ChartMetadata,
  ChartSnapshot,
  ChartStats,
  DiagnosticItem,
  DifficultySummary,
  EncoderProbe,
  ExportStatus,
  InitPayload,
  InspectorTab,
  LibraryItem,
  LogEntry,
  MuriReport,
  SettingsTab,
  SidebarSection,
  TimelineMeta,
  WaveformData,
} from "./types";

const EMPTY_STATS: ChartStats = {
  total_notes: 0,
  tap_count: 0,
  hold_count: 0,
  slide_count: 0,
  touch_count: 0,
  touch_hold_count: 0,
  break_count: 0,
  ex_count: 0,
  max_dx_score: 0,
  duration_sec: 0,
  avg_nps: 0,
  peak_nps: 0,
  density_buckets: [],
};

const EMPTY_MURI: MuriReport = {
  summary: {
    muriCount: 0,
    warningCount: 0,
    overlap: 0,
    tapOnSlide: 0,
    slideHeadTap: 0,
    slideTooFast: 0,
    multiTouch: 0,
  },
  items: [],
};

const EMPTY_TIMELINE: TimelineMeta = {
  bpmPoints: [],
  noteTicks: [],
  firstOffsetSec: 0,
};

const DEFAULT_SETTINGS: AppSettings = {
  theme_id: "dark",
  locale: "zh-CN",
  enable_alpha_syntax: false,
  auto_muri_analysis: true,
  editor_font_size: 18,
  editor_soft_wrap: false,
  swap_layout: false,
  library_dir: null,
  recent_paths: [],
  custom_sfx_dir: null,
  player: {
    note_speed: 7.5,
    touch_speed: 7.5,
    note_scale: 1.0,
    layout_square_scale: 0.95,
    background_brightness_inner: 0.2,
    background_brightness_outer: 0.5,
    skin_preset: "Dx",
    custom_skin_dir: null,
    judge_line_style: "Default",
    show_guide_arcs: true,
    show_touch_grid: false,
    show_muri_overlay: false,
    show_judge_text: true,
    show_slide_judge: true,
    center_display: "Off",
    firework_style: "Standard",
    legacy_star_order: false,
    slide_shrink_animation: false,
    enable_alpha_effects: false,
  },
  audio: {
    bgm_volume: 0.30,
    sfx_volume: 0.30,
    offset_ms: 0,
    playback_rate: 1.0,
    muted: false,
  },
  muri: {
    static_tap_on_slide_ms: 200,
    tap_on_slide_warning_ms: 150,
    slide_head_tap_ms: 150,
    overlap_threshold_ms: 33.33,
    hand_radius_px: 30,
    hand_cluster_max_px: 180,
    hand_radius_wifi_px: 100,
    release_delay_sec: 1 / 60,
    slide_leading_sec: 5 / 60,
    slide_critical_sec: 14 / 60,
    wifi_need_c: false,
    enable_dynamic: true,
  },
  export: {
    width: 1080,
    height: 1080,
    fps: 60,
    codec: "H264",
    accel: "AutoHardwareThenSoftware",
    render_backend: "AutoGpuThenCpu",
    crf: 20,
    bitrate_kbps: null,
    start_sec: 0,
    end_sec: null,
    bgm_volume: 0.30,
    sfx_volume: 0.30,
    hw_decode_pv: true,
    pv_video_path: null,
    bg_image_path: null,
    output_path: "output.mp4",
    ffmpeg_backend: "Auto",
    ffmpeg_bin: "ffmpeg",
  },
};

export interface EditorBridge {
  revealLine: (line0: number, col0?: number) => void;
  insertAtCursor: (text: string) => void;
  getSelectedText: () => string;
  replaceSelection: (text: string) => void;
}

let editorBridge: EditorBridge | null = null;

export function registerEditorBridge(bridge: EditorBridge | null): void {
  editorBridge = bridge;
}

export function jumpToLineAndTime(line0: number, col0: number, timeSec?: number): void {
  editorBridge?.revealLine(Math.max(0, line0), Math.max(0, col0));
  if (typeof timeSec === "number" && Number.isFinite(timeSec)) {
    void seekTo(timeSec);
  }
}

export function insertInEditor(text: string): void {
  if (editorBridge) {
    editorBridge.insertAtCursor(text);
  } else {
    void appendSnippet(text);
  }
}

export const settings = signal<AppSettings>(DEFAULT_SETTINGS);
export const chartText = signal("");
export const activeDifficulty = signal(5);
export const difficulties = signal<DifficultySummary[]>([]);
export const metadata = signal<ChartMetadata>({
  title: "",
  artist: "",
  designer: "",
  wholeBpm: "120",
  firstOffsetSec: "0",
  activeLevel: "",
  activeDesigner: "",
});
export const stats = signal<ChartStats>(EMPTY_STATS);
export const diagnostics = signal<DiagnosticItem[]>([]);
export const muriReport = signal<MuriReport>(EMPTY_MURI);
export const bookmarks = signal<BookmarkItem[]>([]);
export const timelineMeta = signal<TimelineMeta>(EMPTY_TIMELINE);
export const waveform = signal<WaveformData | null>(null);
export const dirty = signal(false);

export const maidataPath = signal<string | null>(null);
export const bgmPath = signal<string | null>(null);
export const coverPath = signal<string | null>(null);

export const libraryDir = signal<string | null>(null);
export const libraryItems = signal<LibraryItem[]>([]);
export const libraryQuery = signal("");

export const playheadSec = signal(0);
export const durationSec = signal(4);
export const isPlaying = signal(false);
export const followEnabled = signal(false);
export const loopRange = signal<[number, number] | null>(null);
export const timelineZoom = signal(1);
export const timelineViewStart = signal(0);

export interface FollowRange {
  startLine: number;
  startCol: number;
  endLine: number;
  endCol: number;
}

/** 播放或定位时二分查找此刻对应的谱面源码区间（0-based）。 */
export const activeFollowRange = computed<FollowRange | null>(() => {
  if (!followEnabled() && !isPlaying()) return null;
  const spans = timelineMeta().followSpans;
  if (!spans || spans.length === 0) return null;
  const t = playheadSec();
  if (t + 0.01 < spans[0][0]) return null;
  let lo = 0;
  let hi = spans.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (spans[mid][0] <= t + 0.01) lo = mid + 1;
    else hi = mid;
  }
  const idx = lo - 1;
  if (idx < 0) return null;
  const s = spans[idx];
  return {
    startLine: s[1],
    startCol: s[2],
    endLine: s[3],
    endCol: s[4],
  };
});

export async function openExternalUrl(url: string): Promise<void> {
  await host.call("app.openUrl", { url });
}

export const cursorLine = signal(1);
export const cursorCol = signal(1);
export const cursorTimeSec = signal(0);
export const selectionCommas = signal(0);
export const selectionBeats = signal(0);

export const showSidebar = signal(true);
export const sidebarSection = signal<SidebarSection>("project");
export const showBottom = signal(true);
export const bottomTab = signal<BottomTab>("waveform");
export const showInspector = signal(false);
export const inspectorTab = signal<InspectorTab>("stats");
export const findOpen = signal(false);

export const settingsOpen = signal(false);
export const settingsTab = signal<SettingsTab>("general");
export const exportOpen = signal(false);
export const coverModalOpen = signal(false);

export const encoderProbe = signal<EncoderProbe>({
  ffmpeg_available: false,
  hwaccels: [],
  encoders: [],
});
export const exportStatus = signal<ExportStatus>({ state: "idle" });
export const logs = signal<LogEntry[]>([]);
export const toastMessage = signal<string | null>(null);

let toastTimer: ReturnType<typeof setTimeout> | null = null;
export function showToast(msg: string): void {
  toastMessage.set(msg);
  if (toastTimer !== null) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toastMessage.set(null);
    toastTimer = null;
  }, 2600);
}

function applySnapshot(snap: ChartSnapshot): void {
  batch(() => {
    activeDifficulty.set(snap.activeDifficulty);
    difficulties.set(snap.difficulties);
    metadata.set(snap.metadata);
    stats.set(snap.stats);
    diagnostics.set(snap.diagnostics);
    muriReport.set(snap.muri);
    bookmarks.set(snap.bookmarks ?? []);
    timelineMeta.set(snap.timeline ?? EMPTY_TIMELINE);
    durationSec.set(snap.durationSec);
    dirty.set(snap.dirty);
  });
}

function applyInitPayload(p: InitPayload): void {
  applyAppTheme(p.settings.theme_id);
  initI18n(p.settings.locale);
  batch(() => {
    settings.set(p.settings);
    chartText.set(p.chartText);
    applySnapshot(p.snapshot);
    waveform.set(p.waveform);
    playheadSec.set(p.playheadSec);
    isPlaying.set(p.isPlaying);
    followEnabled.set(p.isPlaying);
    loopRange.set(p.loopRange);
    timelineViewStart.set(0);
    timelineZoom.set(1);
    maidataPath.set(p.maidataPath);
    bgmPath.set(p.bgmPath);
    coverPath.set(p.coverPath);
    libraryDir.set(p.settings.library_dir);
    encoderProbe.set(p.encoderProbe);
    exportStatus.set(p.exportStatus);
    logs.set(p.logs);
  });
}

function appendLog(entry: LogEntry | undefined): void {
  if (!entry) return;
  logs.update((list) => {
    const next = [...list, entry];
    return next.length > 160 ? next.slice(next.length - 160) : next;
  });
}

export async function bootStore(): Promise<void> {
  applyAppTheme("dark");
  initI18n("zh-CN");

  host.on("playback.tick", (ev: unknown) => {
    const d = ev as { playheadSec: number; isPlaying: boolean; durationSec: number };
    batch(() => {
      playheadSec.set(d.playheadSec);
      isPlaying.set(d.isPlaying);
      if (d.isPlaying) followEnabled.set(true);
      if (d.durationSec > 0) durationSec.set(d.durationSec);
    });
  });

  host.on("audio.ready", (ev: unknown) => {
    const d = ev as {
      bgmPath: string | null;
      waveform: WaveformData | null;
      durationSec: number;
      logs?: LogEntry[];
    };
    batch(() => {
      bgmPath.set(d.bgmPath);
      waveform.set(d.waveform);
      if (d.durationSec > 0) durationSec.set(d.durationSec);
      if (d.logs) logs.set(d.logs);
    });
  });

  host.on("cover.ready", (ev: unknown) => {
    const d = ev as { coverPath: string | null; logs?: LogEntry[] };
    batch(() => {
      coverPath.set(d.coverPath);
      if (d.logs) logs.set(d.logs);
    });
  });

  host.on("muri.ready", (ev: unknown) => {
    applySnapshot(ev as ChartSnapshot);
  });

  host.on("encoder.probe", (ev: unknown) => {
    encoderProbe.set(ev as EncoderProbe);
  });

  host.on("export.status", (ev: unknown) => {
    exportStatus.set(ev as ExportStatus);
  });

  host.on("log.push", (ev: unknown) => {
    appendLog(ev as LogEntry);
  });

  host.on("chart.reloaded", (ev: unknown) => {
    applyInitPayload(ev as InitPayload);
  });

  const init = (await host.call("app.init", {})) as InitPayload;
  applyInitPayload(init);
  if (init.settings.library_dir) {
    void scanLibrary(init.settings.library_dir);
  }
}

let updateSeq = 0;

export async function updateChartText(nextText: string): Promise<void> {
  chartText.set(nextText);
  const seq = ++updateSeq;
  const snap = (await host.call("chart.update", { text: nextText })) as ChartSnapshot;
  if (seq === updateSeq) {
    applySnapshot(snap);
  }
}

export async function selectDifficulty(slot: number): Promise<void> {
  const res = (await host.call("chart.setDifficulty", { slot })) as {
    chartText: string;
    snapshot: ChartSnapshot;
    settings?: AppSettings | null;
    log?: LogEntry;
  };
  batch(() => {
    chartText.set(res.chartText);
    if (res.settings) {
      settings.set(res.settings);
    }
    applySnapshot(res.snapshot);
    appendLog(res.log);
  });
}

export async function addDifficulty(slot: number): Promise<void> {
  const res = (await host.call("chart.addDifficulty", { slot })) as {
    chartText: string;
    snapshot: ChartSnapshot;
    log?: LogEntry;
  };
  batch(() => {
    chartText.set(res.chartText);
    applySnapshot(res.snapshot);
    appendLog(res.log);
  });
}

export async function deleteDifficulty(slot: number): Promise<void> {
  const res = (await host.call("chart.deleteDifficulty", { slot })) as {
    chartText: string;
    snapshot: ChartSnapshot;
    log?: LogEntry;
  };
  batch(() => {
    chartText.set(res.chartText);
    applySnapshot(res.snapshot);
    appendLog(res.log);
  });
}

export async function runTransform(
  op:
    | "mirror"
    | "rotate"
    | "resetLane1"
    | "format"
    | "fullwidth"
    | "autoDuration"
    | "stripAlpha",
  extra?: { axis?: "h" | "v" | "both"; steps?: number },
): Promise<void> {
  const selected = editorBridge?.getSelectedText() ?? "";
  if (selected.length > 0 && op !== "format") {
    const res = (await host.call("chart.transform", {
      op,
      selectionText: selected,
      ...extra,
    })) as { transformedSelection?: string };
    if (res.transformedSelection !== undefined) {
      editorBridge?.replaceSelection(res.transformedSelection);
      return;
    }
  }
  const res = (await host.call("chart.transform", { op, ...extra })) as {
    chartText: string;
    snapshot: ChartSnapshot;
    log?: LogEntry;
  };
  batch(() => {
    chartText.set(res.chartText);
    applySnapshot(res.snapshot);
    appendLog(res.log);
  });
}

export async function appendSnippet(snippet: string): Promise<void> {
  const res = (await host.call("chart.appendSnippet", { snippet })) as {
    chartText: string;
    snapshot: ChartSnapshot;
  };
  batch(() => {
    chartText.set(res.chartText);
    applySnapshot(res.snapshot);
  });
}

export async function updateMetadata(patch: Partial<ChartMetadata>): Promise<void> {
  metadata.update((m) => ({ ...m, ...patch }));
  const snap = (await host.call("meta.update", patch)) as ChartSnapshot;
  applySnapshot(snap);
}

export async function updateCursor(line0: number, col0: number): Promise<void> {
  const res = (await host.call("cursor.update", { line: line0, col: col0 })) as {
    line: number;
    col: number;
    timeSec: number;
  };
  batch(() => {
    cursorLine.set(res.line);
    cursorCol.set(res.col);
    cursorTimeSec.set(res.timeSec);
  });
}

export async function updateSelectionSummary(text: string): Promise<void> {
  if (!text) {
    batch(() => {
      selectionCommas.set(0);
      selectionBeats.set(0);
    });
    return;
  }
  const res = (await host.call("chart.selectionBeats", { text })) as {
    commas: number;
    beats: number;
  };
  batch(() => {
    selectionCommas.set(res.commas);
    selectionBeats.set(res.beats);
  });
}

export async function jumpEditorToTime(sec: number): Promise<void> {
  const res = (await host.call("chart.timeToCursor", { sec })) as {
    line: number;
    col: number;
  };
  editorBridge?.revealLine(res.line, res.col);
}

export async function togglePlay(): Promise<void> {
  const res = (await host.call("playback.toggle", {})) as {
    isPlaying: boolean;
    playheadSec: number;
  };
  batch(() => {
    isPlaying.set(res.isPlaying);
    followEnabled.set(true);
    playheadSec.set(res.playheadSec);
  });
}

export async function stopPlay(): Promise<void> {
  const res = (await host.call("playback.stop", {})) as {
    isPlaying: boolean;
    playheadSec: number;
  };
  batch(() => {
    isPlaying.set(res.isPlaying);
    followEnabled.set(false);
    playheadSec.set(res.playheadSec);
  });
}

export async function seekTo(sec: number): Promise<void> {
  const clamped = Math.max(0, Math.min(durationSec(), sec));
  batch(() => {
    playheadSec.set(clamped);
    followEnabled.set(true);
  });
  const res = (await host.call("playback.seek", { sec: clamped })) as {
    playheadSec: number;
  };
  playheadSec.set(res.playheadSec);
}

export async function stepBeat(deltaBeats: number): Promise<void> {
  followEnabled.set(true);
  const res = (await host.call("playback.stepBeat", { deltaBeats })) as {
    playheadSec: number;
  };
  playheadSec.set(res.playheadSec);
}

export async function setLoop(range: [number, number] | null): Promise<void> {
  loopRange.set(range);
  await host.call("playback.setLoop", { range });
}

export async function patchSettings(mutate: (draft: AppSettings) => void): Promise<void> {
  const cur = settings();
  const next: AppSettings = JSON.parse(JSON.stringify(cur));
  mutate(next);
  next.player.enable_alpha_effects = next.enable_alpha_syntax;
  if (next.theme_id !== cur.theme_id) {
    applyAppTheme(next.theme_id);
  }
  if (next.locale !== cur.locale) {
    applyLocale(next.locale);
  }
  settings.set(next);

  const res = (await host.call("settings.patch", { settings: next })) as {
    settings: AppSettings;
    snapshot: ChartSnapshot | null;
  };
  batch(() => {
    settings.set(res.settings);
    if (res.snapshot) {
      applySnapshot(res.snapshot);
    }
  });
}

export async function toggleAlphaSyntax(): Promise<void> {
  await patchSettings((s) => {
    s.enable_alpha_syntax = !s.enable_alpha_syntax;
  });
}

export async function toggleLayoutSwap(): Promise<void> {
  await patchSettings((s) => {
    s.swap_layout = !s.swap_layout;
  });
}

export async function runMuriCheck(): Promise<void> {
  const res = (await host.call("muri.run", {})) as {
    snapshot: ChartSnapshot;
    log?: LogEntry;
  };
  batch(() => {
    applySnapshot(res.snapshot);
    appendLog(res.log);
    showInspector.set(true);
    inspectorTab.set("muri");
  });
}

export async function newProject(): Promise<void> {
  const init = (await host.call("file.new", {})) as InitPayload;
  applyInitPayload(init);
}

export async function openChartPath(path: string): Promise<void> {
  const init = (await host.call("file.open", { path })) as InitPayload;
  applyInitPayload(init);
}

export async function openChartDialog(): Promise<void> {
  if (isWeb) {
    await host.call("web.pickAndOpenChart", {});
    return;
  }
  const path = await FileDialog.openFile({
    filters: [{ name: "Simai", extensions: ["txt", "simai"] }],
  });
  if (!path) return;
  await openChartPath(path);
}

export async function openFolderDialog(): Promise<void> {
  if (isWeb) {
    await host.call("web.pickAndOpenFolder", {});
    return;
  }
  await pickLibraryDir();
}

export async function openAudioPath(path: string): Promise<void> {
  await host.call("file.openBgm", { path });
}

export async function openAudioDialog(): Promise<void> {
  if (isWeb) {
    await host.call("web.pickAndOpenAudio", {});
    return;
  }
  const path = await FileDialog.openFile({
    filters: [{ name: "Audio", extensions: ["mp3", "ogg", "wav", "flac"] }],
  });
  if (!path) return;
  await openAudioPath(path);
}

export async function openCoverPath(path: string): Promise<void> {
  await host.call("file.openCover", { path });
}

export async function openCoverDialog(): Promise<void> {
  if (isWeb) {
    await host.call("web.pickAndOpenCover", {});
    return;
  }
  const path = await FileDialog.openFile({
    filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg"] }],
  });
  if (!path) return;
  await openCoverPath(path);
}

export async function saveChartDialog(forceSaveAs = false): Promise<void> {
  if (isWeb) {
    const res = (await host.call("web.saveChart", {})) as {
      dirty?: boolean;
      log?: LogEntry;
    };
    batch(() => {
      if (typeof res?.dirty === "boolean") dirty.set(res.dirty);
      appendLog(res?.log);
    });
    showToast("maidata.txt");
    return;
  }
  let target = forceSaveAs ? null : maidataPath();
  if (!target) {
    target = await FileDialog.saveFile({
      fileName: "maidata.txt",
      filters: [{ name: "Simai", extensions: ["txt"] }],
    });
  }
  if (!target) return;
  const res = (await host.call("file.save", { path: target })) as {
    maidataPath?: string;
    dirty?: boolean;
    log?: LogEntry;
  };
  batch(() => {
    if (res.maidataPath) maidataPath.set(res.maidataPath);
    if (typeof res.dirty === "boolean") dirty.set(res.dirty);
    appendLog(res.log);
  });
  showToast(fileBaseName(target) ?? "Saved");
}

export async function exportPlainDialog(): Promise<void> {
  if (isWeb) {
    const res = (await host.call("web.exportPlain", {})) as { log?: LogEntry };
    appendLog(res?.log);
    showToast("chart_plain.txt");
    return;
  }
  const path = await FileDialog.saveFile({
    fileName: "chart_plain.txt",
    filters: [{ name: "Text", extensions: ["txt"] }],
  });
  if (!path) return;
  const res = (await host.call("file.exportPlain", { path })) as { log?: LogEntry };
  appendLog(res.log);
  showToast(fileBaseName(path) ?? "Exported");
}

export async function packZipDialog(): Promise<void> {
  const base = (metadata().title.trim() || "chart").replace(/[\\/:*?"<>|]/g, "_");
  if (isWeb) {
    const res = (await host.call("web.packZip", { fileName: `${base}.zip` })) as {
      ok?: boolean;
      count?: number;
      error?: string;
      log?: LogEntry;
    };
    appendLog(res?.log);
    showToast(res?.ok ? `${base}.zip (${res.count ?? 1})` : (res?.error ?? "Failed"));
    return;
  }
  const path = await FileDialog.saveFile({
    fileName: `${base}.zip`,
    filters: [{ name: "ZIP", extensions: ["zip"] }],
  });
  if (!path) return;
  const res = (await host.call("file.packZip", { path })) as {
    ok: boolean;
    count?: number;
    error?: string;
    log?: LogEntry;
  };
  appendLog(res.log);
  showToast(res.ok ? `${fileBaseName(path)} (${res.count ?? 1})` : (res.error ?? "Failed"));
}

export async function scanLibrary(dir?: string): Promise<void> {
  const res = (await host.call("library.scan", dir ? { dir } : {})) as {
    dir: string | null;
    items: LibraryItem[];
  };
  batch(() => {
    libraryDir.set(res.dir);
    libraryItems.set(res.items ?? []);
  });
}

export async function pickLibraryDir(): Promise<void> {
  const dir = await FileDialog.openFolder({});
  if (!dir) return;
  await scanLibrary(dir);
}

export async function pickCustomSkinFolder(): Promise<void> {
  const dir = await FileDialog.openFolder({});
  if (!dir) return;
  await patchSettings((s) => {
    s.player.custom_skin_dir = dir;
  });
}

export async function pickCustomSfxFolder(): Promise<void> {
  const dir = await FileDialog.openFolder({});
  if (!dir) return;
  await patchSettings((s) => {
    s.custom_sfx_dir = dir;
  });
}

export async function startVideoExportDialog(): Promise<void> {
  const codec = settings().export.codec;
  const ext = codec === "Vp9" ? "webm" : codec === "Gif" ? "gif" : "mp4";
  const path = await FileDialog.saveFile({
    fileName: `mapperdx_export.${ext}`,
    filters: [{ name: "Video", extensions: [ext] }],
  });
  if (!path) return;
  exportOpen.set(true);
  await host.call("export.start", { outputPath: path });
}

export async function cancelVideoExport(): Promise<void> {
  await host.call("export.cancel", {});
}

export async function exportWavDialog(): Promise<void> {
  const base = (metadata().title.trim() || "chart").replace(/[\\/:*?"<>|]/g, "_");
  const path = await FileDialog.saveFile({
    fileName: `${base}_mix.wav`,
    filters: [{ name: "WAV", extensions: ["wav"] }],
  });
  if (!path) return;
  const res = (await host.call("export.audioWav", { outputPath: path })) as {
    ok: boolean;
    error?: string;
    log?: LogEntry;
  };
  appendLog(res.log);
  showToast(res.ok ? `${fileBaseName(path)}` : (res.error ?? "Failed"));
}

export async function exportCoverPngDialog(opts: {
  width: number;
  height: number;
  timeSec: number;
}): Promise<void> {
  const base = (metadata().title.trim() || "cover").replace(/[\\/:*?"<>|]/g, "_");
  if (isWeb) {
    const res = (await host.call("web.exportCoverPng", {
      fileName: `${base}_cover.png`,
      ...opts,
    })) as { ok?: boolean; error?: string; log?: LogEntry };
    appendLog(res?.log);
    showToast(res?.ok ? `${base}_cover.png` : (res?.error ?? "Failed"));
    return;
  }
  const path = await FileDialog.saveFile({
    fileName: `${base}_cover.png`,
    filters: [{ name: "PNG", extensions: ["png"] }],
  });
  if (!path) return;
  const res = (await host.call("export.coverPng", { outputPath: path, ...opts })) as {
    ok: boolean;
    error?: string;
    log?: LogEntry;
  };
  appendLog(res.log);
  showToast(res.ok ? `${fileBaseName(path)}` : (res.error ?? "Failed"));
}

export async function runMediaPrependBlank(seconds: number, adjustOffset: boolean): Promise<void> {
  const path = await FileDialog.saveFile({
    fileName: "track_padded.mp3",
    filters: [{ name: "Audio", extensions: ["mp3", "ogg", "wav"] }],
  });
  if (!path) return;
  const res = (await host.call("media.run", {
    op: "prependBlank",
    outputPath: path,
    seconds,
    adjustOffset,
  })) as { ok: boolean; snapshot?: ChartSnapshot | null; error?: string; log?: LogEntry };
  if (res.snapshot) applySnapshot(res.snapshot);
  appendLog(res.log);
  showToast(res.ok ? `${fileBaseName(path)}` : (res.error ?? "Failed"));
}

export async function runMediaConvertAudio(ext: "mp3" | "ogg" | "wav"): Promise<void> {
  const path = await FileDialog.saveFile({
    fileName: `track.${ext}`,
    filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
  });
  if (!path) return;
  const res = (await host.call("media.run", {
    op: "convertAudio",
    outputPath: path,
  })) as { ok: boolean; error?: string; log?: LogEntry };
  appendLog(res.log);
  showToast(res.ok ? `${fileBaseName(path)}` : (res.error ?? "Failed"));
}

export async function runMediaCompressPv(): Promise<void> {
  const inputPath = await FileDialog.openFile({
    filters: [{ name: "Video", extensions: ["mp4", "mkv", "mov", "webm"] }],
  });
  if (!inputPath) return;
  const outputPath = await FileDialog.saveFile({
    fileName: "pv.mp4",
    filters: [{ name: "MP4", extensions: ["mp4"] }],
  });
  if (!outputPath) return;
  const res = (await host.call("media.run", {
    op: "compressPv",
    inputPath,
    outputPath,
  })) as { ok: boolean; error?: string; log?: LogEntry };
  appendLog(res.log);
  showToast(res.ok ? `${fileBaseName(outputPath)}` : (res.error ?? "Failed"));
}

export function handleDroppedUris(uris: string[]): void {
  for (const raw of uris) {
    const clean = decodeURIComponent(raw.replace(/^file:\/\//, ""));
    const low = clean.toLowerCase();
    if (low.endsWith(".txt") || low.endsWith(".simai")) {
      void openChartPath(clean);
    } else if (
      low.endsWith(".mp3") ||
      low.endsWith(".ogg") ||
      low.endsWith(".wav") ||
      low.endsWith(".flac")
    ) {
      void openAudioPath(clean);
    } else if (low.endsWith(".png") || low.endsWith(".jpg") || low.endsWith(".jpeg")) {
      void openCoverPath(clean);
    }
  }
}

export function fileBaseName(path: string | null): string | null {
  if (!path) return null;
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

export function formatTimecode(sec: number): string {
  const s = Math.max(0, sec);
  const mins = Math.floor(s / 60);
  const rem = s - mins * 60;
  return `${String(mins).padStart(2, "0")}:${rem.toFixed(2).padStart(5, "0")}`;
}
