import { createPlayer } from "./dist/nsh.js";
import * as glue from "./dist/mapperdx_web_editor.js";

const ASSETS_BASE = "../../assets";
const SETTINGS_KEY = "mapperdx_web_editor_settings_v1";
const AUDIO_CANDIDATES = ["track.mp3", "track.ogg", "track.wav", "track.flac", "track.m4a"];
const COVER_CANDIDATES = ["bg.png", "bg.jpg", "bg.jpeg", "bg.webp"];
const SFX_KEY_BY_PATH = {
  "SFX/answer.wav": "answer",
  "SFX/tap_perfect.wav": "tap",
  "SFX/tap_ex.wav": "ex",
  "SFX/break.wav": "break",
  "SFX/slide.wav": "slide",
  "SFX/break_slide.wav": "break_slide",
  "SFX/touch.wav": "touch",
  "SFX/touch_hanabi.wav": "hanabi",
};

const bootStatus = document.getElementById("bootStatus");
const bootText = document.getElementById("bootText");
const bootErr = document.getElementById("bootErr");

let nshPlayer = null;
let webCanvasPlayer = null;
let durationSec = 4;
let playheadSec = 0;
let isPlaying = false;
let playbackRate = 1.0;
let bgmVolume = 0.30;
let sfxVolume = 0.30;
let muted = false;
let loopRange = null;
let loadedSkin = "";
let bgmFileBytes = null;
let bgmFileName = null;
let coverFileBytes = null;
let coverFileName = null;

// Web Audio API 播放与波形提取（SFX 保持原始电平，BGM 峰值归一化）
const SFX_LOOKAHEAD_SEC = 0.045;
const SFX_BG_LOOKAHEAD_SEC = 1.5;
const BG_SCHEDULER_INTERVAL_MS = 200;
let audioCtx = null;
let audioBuffer = null;
let audioSource = null;
let bgmGainNode = null;
let bgmNormGain = 1.0;
let sfxBusGain = null;
let clockBaseWall = 0;
let clockBaseSong = 0;
let smoothSongPos = -1;
let smoothWallMs = 0;
let sfxEvents = [];
let nextSfxIdx = 0;
let sfxDecodePromise = null;
let bgSchedulerTimer = null;
let mediaLoadEpoch = 0;
const sfxRawMap = new Map();
const sfxBufferMap = new Map();
const activeSfxSources = new Set();
const skinBundleCache = new Map();

function computeBgmPeakNormGain(buffer) {
  const chCount = buffer.numberOfChannels;
  const frames = buffer.length;
  let peak = 0;
  for (let c = 0; c < chCount; c++) {
    const data = buffer.getChannelData(c);
    for (let i = 0; i < frames; i++) {
      const ax = Math.abs(data[i]);
      if (ax > peak) peak = ax;
    }
  }
  if (peak <= 1e-6) return 1.0;
  return Math.min(4.0, 1.0 / Math.max(peak, 1e-4));
}

function ensureAudioCtx() {
  if (!audioCtx) {
    audioCtx = new AudioContext();
    sfxBusGain = audioCtx.createGain();
    sfxBusGain.gain.value = muted ? 0 : sfxVolume;
    sfxBusGain.connect(audioCtx.destination);
  }
  if (audioCtx.state === "suspended") void audioCtx.resume();
  return audioCtx;
}

function stopActiveSfxNodes() {
  for (const src of activeSfxSources) {
    try {
      src.onended = null;
      src.stop();
      src.disconnect();
    } catch {
      // ignore
    }
  }
  activeSfxSources.clear();
}

function stopAudioNode() {
  stopActiveSfxNodes();
  if (audioSource) {
    try {
      audioSource.onended = null;
      audioSource.stop();
      audioSource.disconnect();
    } catch {
      // ignore
    }
    audioSource = null;
  }
}

function currentSongTime() {
  if (!isPlaying) return playheadSec;
  const nowMs = performance.now();
  const raw =
    audioCtx && audioBuffer && audioSource
      ? clockBaseSong + (audioCtx.currentTime - clockBaseWall) * playbackRate
      : clockBaseSong + ((nowMs - clockBaseWall) / 1000) * playbackRate;
  if (smoothSongPos < 0) {
    smoothSongPos = raw;
    smoothWallMs = nowMs;
    return raw;
  }
  const dt = Math.min(0.05, Math.max(0, (nowMs - smoothWallMs) / 1000));
  smoothWallMs = nowMs;
  const predicted = smoothSongPos + dt * playbackRate;
  const err = raw - predicted;
  smoothSongPos = Math.abs(err) > 0.045 ? raw : Math.max(smoothSongPos, predicted + err * 0.08);
  return smoothSongPos;
}

function syncSfxCursor(sec) {
  let lo = 0;
  let hi = sfxEvents.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (sfxEvents[mid][0] < sec - 0.005) lo = mid + 1;
    else hi = mid;
  }
  nextSfxIdx = lo;
}

function refreshSfxEvents() {
  try {
    sfxEvents = JSON.parse(glue.web_editor_sfx_events());
    syncSfxCursor(playheadSec);
  } catch {
    sfxEvents = [];
  }
}

async function decodeSfxBuffers() {
  if (sfxRawMap.size === 0 || sfxBufferMap.size === sfxRawMap.size) return;
  if (sfxDecodePromise) return sfxDecodePromise;
  const ctx = ensureAudioCtx();
  sfxDecodePromise = Promise.all(
    Array.from(sfxRawMap.entries()).map(async ([key, raw]) => {
      if (sfxBufferMap.has(key)) return;
      try {
        const decoded = await ctx.decodeAudioData(raw.slice(0));
        sfxBufferMap.set(key, decoded);
      } catch {
        // ignore
      }
    }),
  ).finally(() => {
    sfxDecodePromise = null;
  });
  return sfxDecodePromise;
}

function activeSfxLookahead() {
  return document.hidden ? SFX_BG_LOOKAHEAD_SEC : SFX_LOOKAHEAD_SEC;
}

function syncBgScheduler() {
  if (isPlaying && document.hidden) {
    if (bgSchedulerTimer === null) {
      bgSchedulerTimer = setInterval(() => advancePlayback(false), BG_SCHEDULER_INTERVAL_MS);
    }
  } else if (bgSchedulerTimer !== null) {
    clearInterval(bgSchedulerTimer);
    bgSchedulerTimer = null;
  }
}

function flushSfxUpTo(sec, lookaheadSec = activeSfxLookahead()) {
  if (muted || sfxVolume <= 0.01 || !audioCtx || !sfxBusGain || sfxBufferMap.size === 0) return;
  const rate = Math.max(0.25, playbackRate);
  let horizon = Math.min(durationSec, sec + lookaheadSec * rate);
  if (loopRange && loopRange[1] > loopRange[0] + 0.05 && sec < loopRange[1]) {
    horizon = Math.min(horizon, loopRange[1]);
  }
  const nowAudio = audioCtx.currentTime;
  while (nextSfxIdx < sfxEvents.length && sfxEvents[nextSfxIdx][0] <= horizon) {
    const [evSec, kind, gainVal] = sfxEvents[nextSfxIdx++];
    if (sec - evSec > 0.05) continue;
    const buf = sfxBufferMap.get(kind);
    if (!buf) continue;
    const src = audioCtx.createBufferSource();
    const gain = audioCtx.createGain();
    src.buffer = buf;
    gain.gain.value = gainVal ?? 0.30;
    src.connect(gain);
    gain.connect(sfxBusGain);
    activeSfxSources.add(src);
    src.onended = () => {
      activeSfxSources.delete(src);
      try {
        gain.disconnect();
      } catch {
        // ignore
      }
    };
    const when = nowAudio + Math.max(0, (evSec - sec) / rate);
    src.start(when);
  }
}

function startWebAudioClock() {
  stopAudioNode();
  smoothSongPos = -1;
  syncSfxCursor(playheadSec);
  if (!muted && sfxVolume > 0.01) {
    ensureAudioCtx();
    void decodeSfxBuffers()?.then(() => {
      if (isPlaying) flushSfxUpTo(currentSongTime(), activeSfxLookahead());
    });
  }
  if (audioBuffer) {
    const ctx = ensureAudioCtx();
    const src = ctx.createBufferSource();
    const gain = ctx.createGain();
    gain.gain.value = muted ? 0 : bgmVolume * bgmNormGain;
    src.buffer = audioBuffer;
    src.playbackRate.value = playbackRate;
    src.connect(gain);
    gain.connect(ctx.destination);
    const offset = Math.max(0, Math.min(audioBuffer.duration, playheadSec));
    clockBaseWall = ctx.currentTime;
    clockBaseSong = offset;
    src.start(0, offset);
    audioSource = src;
    bgmGainNode = gain;
  } else {
    clockBaseWall = performance.now();
    clockBaseSong = playheadSec;
  }
  flushSfxUpTo(playheadSec, activeSfxLookahead());
  syncBgScheduler();
}

function computeWaveformPeaks(buffer, maxBuckets = 1600) {
  const ch0 = buffer.getChannelData(0);
  const ch1 = buffer.numberOfChannels > 1 ? buffer.getChannelData(1) : ch0;
  const total = ch0.length;
  const buckets = Math.max(120, Math.min(maxBuckets, Math.floor(total / 256) || 120));
  const peaks = [];
  for (let i = 0; i < buckets; i++) {
    const s0 = Math.floor((i / buckets) * total);
    const s1 = Math.max(s0 + 1, Math.floor(((i + 1) / buckets) * total));
    let mn = 0;
    let mx = 0;
    let sq = 0;
    const stride = Math.max(1, Math.floor((s1 - s0) / 128));
    let n = 0;
    for (let j = s0; j < s1; j += stride) {
      const v = (ch0[j] + ch1[j]) * 0.5;
      if (v < mn) mn = v;
      if (v > mx) mx = v;
      sq += v * v;
      n++;
    }
    peaks.push([mn, mx, Math.sqrt(sq / Math.max(1, n))]);
  }
  return { durationSec: buffer.duration, peaks };
}

async function fetchSkin(skin) {
  const key = skin.toLowerCase() === "sd" ? "sd" : "dx";
  if (loadedSkin === key) return;
  let bundle = skinBundleCache.get(key);
  if (!bundle) {
    const paths = glue.web_editor_required_assets(key);
    bundle = new glue.WebAssetBundle();
    await Promise.all(
      paths.map(async (rel) => {
        try {
          const res = await fetch(`${ASSETS_BASE}/${rel}`);
          if (res.ok) bundle.add(rel, new Uint8Array(await res.arrayBuffer()));
        } catch {
          // ignore
        }
      }),
    );
    skinBundleCache.set(key, bundle);
  }
  glue.web_editor_set_skin(key, bundle);
  loadedSkin = key;
}

async function preloadBuiltinSfx() {
  const paths = glue.web_editor_required_sfx();
  await Promise.all(
    paths.map(async (rel) => {
      try {
        const res = await fetch(`${ASSETS_BASE}/${rel}`);
        if (res.ok) {
          const key = SFX_KEY_BY_PATH[rel];
          if (key) sfxRawMap.set(key, await res.arrayBuffer());
        }
      } catch {
        // ignore
      }
    }),
  );
}

function downloadBlob(fileName, blob) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = fileName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function pickLocalFiles({ accept = "", directory = false } = {}) {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    if (accept) input.accept = accept;
    if (directory) {
      input.webkitdirectory = true;
      input.multiple = true;
    }
    input.style.display = "none";
    document.body.appendChild(input);
    let settled = false;
    const finish = (files) => {
      if (settled) return;
      settled = true;
      input.remove();
      resolve(files);
    };
    input.addEventListener("change", () => {
      const files = Array.from(input.files || []).map((file) => ({
        relPath: file.webkitRelativePath || file.name,
        file,
      }));
      finish(files);
    });
    input.addEventListener("cancel", () => finish([]));
    input.click();
  });
}

function clearJsMediaState() {
  stopAudioNode();
  audioBuffer = null;
  bgmNormGain = 1.0;
  bgmFileBytes = null;
  bgmFileName = null;
  coverFileBytes = null;
  coverFileName = null;
}

function resetPlaybackState() {
  stopAudioNode();
  isPlaying = false;
  playheadSec = 0;
  smoothSongPos = -1;
  loopRange = null;
  syncBgScheduler();
}

async function loadFilesBatch(entries, { isFolder = false } = {}) {
  if (!entries || entries.length === 0) return;

  const epoch = ++mediaLoadEpoch;
  const normalized = entries
    .map(({ relPath, file }) => {
      const clean = (relPath || file.name).replace(/\\/g, "/").replace(/^\/+/, "");
      return { clean, base: file.name.toLowerCase(), file };
    })
    .filter((x) => !x.base.startsWith(".") && !x.clean.includes("__MACOSX/"));
  if (normalized.length === 0) return;

  const firstSeg = normalized[0]?.clean.split("/")[0];
  const hasCommonRoot =
    normalized.length > 1 &&
    Boolean(firstSeg) &&
    normalized.every((x) => x.clean.startsWith(`${firstSeg}/`));
  const items = normalized.map((x) => ({
    ...x,
    rel: hasCommonRoot ? x.clean.slice(firstSeg.length + 1) : x.clean,
  }));
  const replaceAll = isFolder || hasCommonRoot;

  const chartItem =
    items.find((x) => x.base === "maidata.txt") ||
    items.find((x) => x.base.endsWith(".simai") || x.base.endsWith(".txt"));

  let audioItem = null;
  for (const cand of AUDIO_CANDIDATES) {
    audioItem = items.find((x) => x.base === cand);
    if (audioItem) break;
  }
  if (!audioItem) {
    audioItem = items.find(
      (x) => x.file.type.startsWith("audio/") || /\.(mp3|ogg|wav|flac|m4a)$/.test(x.base),
    );
  }

  let coverItem = null;
  for (const cand of COVER_CANDIDATES) {
    coverItem = items.find((x) => x.base === cand);
    if (coverItem) break;
  }
  if (!coverItem) {
    coverItem = items.find(
      (x) => x.file.type.startsWith("image/") || /\.(png|jpe?g|webp)$/.test(x.base),
    );
  }

  const extraImages = items.filter(
    (x) =>
      x !== coverItem &&
      (x.file.type.startsWith("image/") || /\.(png|jpe?g|webp)$/.test(x.base)),
  );

  if (chartItem) {
    resetPlaybackState();
    if (replaceAll) {
      clearJsMediaState();
    }
    const text = await chartItem.file.text();
    if (epoch !== mediaLoadEpoch) return;
    const initPayload = JSON.parse(
      glue.web_editor_rpc(
        "web.loadMaidata",
        JSON.stringify({ name: chartItem.file.name, text, resetMedia: replaceAll }),
      ),
    );
    durationSec = initPayload.snapshot?.durationSec || 4;
    refreshSfxEvents();
    nshPlayer?.hostEvent("chart.reloaded", initPayload);
  } else if (replaceAll) {
    // 拖入/选择了不包含谱面的新素材文件夹：清空旧音频、封面与自定义贴图
    resetPlaybackState();
    clearJsMediaState();
    glue.web_editor_clear_custom_images();
    const meta = JSON.parse(
      glue.web_editor_rpc("web.setMediaMeta", JSON.stringify({ clearBgm: true, clearCover: true })),
    );
    durationSec = meta.durationSec || 4;
    nshPlayer?.hostEvent("cover.ready", { coverPath: null });
    nshPlayer?.hostEvent("audio.ready", { bgmPath: null, waveform: null, durationSec });
  }

  if (coverItem) {
    const bytes = new Uint8Array(await coverItem.file.arrayBuffer());
    if (epoch !== mediaLoadEpoch) return;
    coverFileBytes = bytes;
    coverFileName = coverItem.file.name;
    glue.web_editor_set_cover(bytes);
    glue.web_editor_rpc("web.setMediaMeta", JSON.stringify({ coverName: coverItem.file.name }));
    nshPlayer?.hostEvent("cover.ready", { coverPath: coverItem.file.name });
  }

  for (const img of extraImages) {
    const bytes = new Uint8Array(await img.file.arrayBuffer());
    if (epoch !== mediaLoadEpoch) return;
    glue.web_editor_register_custom_image(img.rel, bytes);
  }

  if (audioItem) {
    const raw = await audioItem.file.arrayBuffer();
    if (epoch !== mediaLoadEpoch) return;
    const ctx = ensureAudioCtx();
    let decoded;
    try {
      decoded = await ctx.decodeAudioData(raw.slice(0));
    } catch (err) {
      console.error("[MapperDX Web Audio decode failed]", audioItem.file.name, err);
      nshPlayer?.hostEvent("log.push", {
        id: Date.now(),
        level: "error",
        tag: "AUDIO",
        message: `音频解码失败：${audioItem.file.name}`,
      });
      return;
    }
    if (epoch !== mediaLoadEpoch) return;
    const wasPlaying = isPlaying;
    stopAudioNode();
    bgmFileBytes = new Uint8Array(raw);
    bgmFileName = audioItem.file.name;
    audioBuffer = decoded;
    bgmNormGain = computeBgmPeakNormGain(audioBuffer);
    const waveform = computeWaveformPeaks(audioBuffer);
    const meta = JSON.parse(
      glue.web_editor_rpc(
        "web.setMediaMeta",
        JSON.stringify({ bgmName: audioItem.file.name, audioDurationSec: audioBuffer.duration }),
      ),
    );
    durationSec = meta.durationSec || audioBuffer.duration || 4;
    nshPlayer?.hostEvent("audio.ready", {
      bgmPath: audioItem.file.name,
      waveform,
      durationSec,
    });
    if (wasPlaying) {
      playheadSec = Math.min(playheadSec, durationSec);
      startWebAudioClock();
    }
  }
}

async function collectDroppedFiles(dataTransfer) {
  const out = [];
  const items = Array.from(dataTransfer?.items || []);
  const hasEntries = items.some((it) => typeof it.webkitGetAsEntry === "function");
  if (!hasEntries) {
    for (const f of Array.from(dataTransfer?.files || [])) {
      out.push({ relPath: f.webkitRelativePath || f.name, file: f });
    }
    return out;
  }
  const walk = async (entry, prefix) => {
    if (!entry) return;
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      out.push({ relPath: prefix ? `${prefix}/${entry.name}` : entry.name, file });
    } else if (entry.isDirectory) {
      const reader = entry.createReader();
      const next = prefix ? `${prefix}/${entry.name}` : entry.name;
      while (true) {
        const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
        if (!batch || batch.length === 0) break;
        for (const child of batch) await walk(child, next);
      }
    }
  };
  for (const item of items) {
    const entry = item.webkitGetAsEntry?.();
    if (entry) await walk(entry, "");
  }
  return out;
}

function applyAudioSettings(audioCfg) {
  if (!audioCfg) return;
  bgmVolume = Number(audioCfg.bgm_volume ?? 0.30);
  sfxVolume = Number(audioCfg.sfx_volume ?? 0.30);
  muted = Boolean(audioCfg.muted ?? false);
  const nextRate = Number(audioCfg.playback_rate ?? 1.0);
  if (Math.abs(nextRate - playbackRate) > 1e-3) {
    playbackRate = nextRate;
    if (isPlaying) {
      playheadSec = currentSongTime();
      startWebAudioClock();
    }
  }
  if (bgmGainNode) {
    bgmGainNode.gain.value = muted ? 0 : bgmVolume * bgmNormGain;
  }
  if (sfxBusGain) {
    sfxBusGain.gain.value = muted ? 0 : sfxVolume;
  }
}

async function handleHostCall(method, args = {}) {
  switch (method) {
    case "web.pickAndOpenChart": {
      const files = await pickLocalFiles({ accept: ".txt,.simai" });
      await loadFilesBatch(files);
      return { ok: true };
    }
    case "web.pickAndOpenAudio": {
      const files = await pickLocalFiles({ accept: "audio/*" });
      await loadFilesBatch(files);
      return { ok: true };
    }
    case "web.pickAndOpenCover": {
      const files = await pickLocalFiles({ accept: "image/*" });
      await loadFilesBatch(files);
      return { ok: true };
    }
    case "web.pickAndOpenFolder": {
      const files = await pickLocalFiles({ directory: true });
      await loadFilesBatch(files, { isFolder: true });
      return { ok: true };
    }
    case "web.saveChart": {
      const text = glue.web_editor_serialize_maidata();
      downloadBlob("maidata.txt", new Blob([text], { type: "text/plain;charset=utf-8" }));
      return JSON.parse(glue.web_editor_rpc("web.markSaved", "{}"));
    }
    case "web.exportPlain": {
      const text = glue.web_editor_export_plain_text();
      downloadBlob("chart_plain.txt", new Blob([text], { type: "text/plain;charset=utf-8" }));
      return { log: { id: Date.now(), level: "info", tag: "EXPORT", message: "已导出标准 Simai 文本" } };
    }
    case "web.packZip": {
      const names = ["maidata.txt"];
      const chunks = [new TextEncoder().encode(glue.web_editor_serialize_maidata())];
      if (bgmFileBytes && bgmFileName) {
        names.push(bgmFileName);
        chunks.push(bgmFileBytes);
      }
      if (coverFileBytes && coverFileName) {
        names.push(coverFileName);
        chunks.push(coverFileBytes);
      }
      const sizes = new Uint32Array(chunks.map((c) => c.length));
      const totalLen = chunks.reduce((s, c) => s + c.length, 0);
      const merged = new Uint8Array(totalLen);
      let off = 0;
      for (const c of chunks) {
        merged.set(c, off);
        off += c.length;
      }
      const zipBytes = glue.web_editor_make_zip(names, sizes, merged);
      downloadBlob(args.fileName || "chart.zip", new Blob([zipBytes], { type: "application/zip" }));
      return {
        ok: true,
        count: names.length,
        log: { id: Date.now(), level: "info", tag: "ZIP", message: `已打包 ${names.length} 个文件` },
      };
    }
    case "web.exportCoverPng": {
      const pngBytes = glue.web_editor_render_cover_png(
        Number(args.width || 1280),
        Number(args.height || 720),
        Number(args.timeSec ?? playheadSec),
      );
      downloadBlob(args.fileName || "cover.png", new Blob([pngBytes], { type: "image/png" }));
      return {
        ok: true,
        log: { id: Date.now(), level: "info", tag: "PNG", message: "已导出高清 PNG 截图" },
      };
    }
    case "app.init": {
      try {
        const saved = localStorage.getItem(SETTINGS_KEY);
        if (saved) {
          const parsed = JSON.parse(saved);
          glue.web_editor_rpc("settings.patch", JSON.stringify({ settings: parsed }));
          applyAudioSettings(parsed.audio);
          if (parsed.player?.skin_preset) {
            await fetchSkin(parsed.player.skin_preset);
          }
        }
      } catch {
        // ignore
      }
      const initRes = JSON.parse(glue.web_editor_rpc("app.init", "{}"));
      durationSec = initRes.snapshot?.durationSec || 4;
      refreshSfxEvents();
      return initRes;
    }
    case "settings.patch": {
      const res = JSON.parse(glue.web_editor_rpc(method, JSON.stringify(args)));
      if (res.settings) {
        try {
          localStorage.setItem(SETTINGS_KEY, JSON.stringify(res.settings));
        } catch {
          // ignore
        }
        applyAudioSettings(res.settings.audio);
        if (res.settings.player?.skin_preset) {
          await fetchSkin(res.settings.player.skin_preset);
        }
      }
      return res;
    }
    case "app.openUrl": {
      const url = String(args.url || "");
      if (url.startsWith("https://") || url.startsWith("http://")) {
        window.open(url, "_blank", "noopener,noreferrer");
        return { ok: true };
      }
      return { ok: false };
    }
    case "playback.toggle": {
      const res = JSON.parse(glue.web_editor_rpc(method, JSON.stringify(args)));
      isPlaying = Boolean(res.isPlaying);
      playheadSec = Number(res.playheadSec || 0);
      if (isPlaying) {
        startWebAudioClock();
      } else {
        stopAudioNode();
        syncBgScheduler();
      }
      return res;
    }
    case "playback.stop": {
      stopAudioNode();
      isPlaying = false;
      playheadSec = 0;
      syncBgScheduler();
      return JSON.parse(glue.web_editor_rpc(method, "{}"));
    }
    case "playback.seek":
    case "playback.stepBeat": {
      const res = JSON.parse(glue.web_editor_rpc(method, JSON.stringify(args)));
      playheadSec = Number(res.playheadSec || 0);
      syncSfxCursor(playheadSec);
      if (isPlaying) startWebAudioClock();
      return res;
    }
    case "playback.setLoop": {
      loopRange = Array.isArray(args.range) ? args.range : null;
      return JSON.parse(glue.web_editor_rpc(method, JSON.stringify(args)));
    }
    default: {
      const res = JSON.parse(glue.web_editor_rpc(method, JSON.stringify(args)));
      if (method === "file.new") {
        resetPlaybackState();
        clearJsMediaState();
        durationSec = res?.snapshot?.durationSec || 4;
        refreshSfxEvents();
      } else if (method.startsWith("chart.") || method === "meta.update") {
        if (typeof res?.durationSec === "number") {
          durationSec = res.durationSec;
        } else if (typeof res?.snapshot?.durationSec === "number") {
          durationSec = res.snapshot.durationSec;
        }
        refreshSfxEvents();
      }
      return res;
    }
  }
}

let lastTickEmit = 0;
function advancePlayback(emitUi, now = performance.now()) {
  if (!isPlaying) return;
  let sec = currentSongTime();
  if (loopRange && loopRange[1] > loopRange[0] + 0.05 && sec >= loopRange[1]) {
    playheadSec = loopRange[0];
    startWebAudioClock();
    sec = playheadSec;
    if (emitUi) {
      lastTickEmit = now;
      nshPlayer?.hostEvent("playback.tick", { playheadSec: sec, isPlaying: true, durationSec });
    }
  } else if (sec >= durationSec) {
    stopAudioNode();
    isPlaying = false;
    playheadSec = durationSec;
    syncBgScheduler();
    glue.web_editor_set_clock(playheadSec, false);
    nshPlayer?.hostEvent("playback.tick", { playheadSec, isPlaying: false, durationSec });
  } else {
    playheadSec = sec;
    flushSfxUpTo(sec, activeSfxLookahead());
    glue.web_editor_set_clock(sec, true);
    if (emitUi && now - lastTickEmit >= 8) {
      lastTickEmit = now;
      nshPlayer?.hostEvent("playback.tick", { playheadSec: sec, isPlaying: true, durationSec });
    }
  }
}

function playbackLoop(now) {
  if (!document.hidden) {
    advancePlayback(true, now);
    if (webCanvasPlayer) {
      try {
        webCanvasPlayer.render_if_needed();
      } catch (err) {
        console.error("[MapperDX Web Canvas]", err);
      }
    }
  }
  requestAnimationFrame(playbackLoop);
}

async function boot() {
  try {
    bootText.textContent = "正在启动 NSH WebAssembly 运行时...";
    const container = document.getElementById("app");
    nshPlayer = await createPlayer(container, {
      wasm: "./dist/mapperdx_web_editor_bg.wasm",
      glue: "./dist/mapperdx_web_editor.js",
      host: {
        call: (name, args) => handleHostCall(name, args),
        post: (name, args) => { void handleHostCall(name, args); },
      },
      onError: (err) => console.error("[MapperDX Web]", err),
    });

    bootText.textContent = "正在加载内置皮肤、字体与街机打击音效...";
    await Promise.all([
      fetchSkin("dx"),
      preloadBuiltinSfx(),
      fetch(`${ASSETS_BASE}/fonts/XiaolaiMono-Regular.subset.ttf`)
        .then((r) => (r.ok ? r.arrayBuffer() : null))
        .then((buf) => {
          if (buf) glue.web_editor_register_font(new Uint8Array(buf));
        })
        .catch(() => {}),
    ]);

    bootText.textContent = "正在挂载 MapperDX 编辑器界面...";
    nshPlayer.registerComponent("mapperdx/player", () => {
      const canvas = document.createElement("canvas");
      canvas.style.width = "100%";
      canvas.style.height = "100%";
      canvas.style.display = "block";
      canvas.width = 512;
      canvas.height = 512;
      let destroyed = false;
      let localPlayer = null;

      const syncSize = () => {
        const rect = canvas.getBoundingClientRect();
        if (rect.width < 4 || rect.height < 4) return;
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const w = Math.max(16, Math.floor(rect.width * dpr));
        const h = Math.max(16, Math.floor(rect.height * dpr));
        if (canvas.width !== w || canvas.height !== h) {
          canvas.width = w;
          canvas.height = h;
          localPlayer?.resize(w, h);
        }
      };

      const ro = new ResizeObserver(syncSize);
      ro.observe(canvas);

      queueMicrotask(async () => {
        syncSize();
        try {
          const p = await glue.WebCanvasPlayer.create(canvas);
          if (destroyed) {
            p.free();
            return;
          }
          localPlayer = p;
          webCanvasPlayer = p;
          syncSize();
          p.render_if_needed();
        } catch (err) {
          console.error("[MapperDX WebGPU/WebGL2 init failed]", err);
        }
      });

      return {
        element: canvas,
        setProp() {},
        destroy() {
          destroyed = true;
          ro.disconnect();
          if (webCanvasPlayer === localPlayer) webCanvasPlayer = null;
          localPlayer?.free();
          localPlayer = null;
        },
      };
    });

    const appCode = glue.web_editor_app_js();
    await nshPlayer.runSource(appCode, {
      appId: "io.mapperdx.editor.web",
      capabilities: JSON.stringify({ host: ["*"] }),
      name: "App.tsx",
    });

    bootStatus.classList.add("hidden");
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) {
        // 切到后台前立即按长窗口排好打击音，并启动定时器兜底
        advancePlayback(false);
        syncBgScheduler();
      } else {
        syncBgScheduler();
        advancePlayback(true);
      }
    });
    requestAnimationFrame(playbackLoop);

    // 全局支持拖入谱面文件夹 / 谱面 / 音频 / 封面
    window.addEventListener("dragover", (e) => e.preventDefault());
    window.addEventListener("drop", async (e) => {
      e.preventDefault();
      const entries = await collectDroppedFiles(e.dataTransfer);
      const hasDir = Array.from(e.dataTransfer?.items || []).some(
        (it) => it.webkitGetAsEntry?.()?.isDirectory,
      );
      await loadFilesBatch(entries, { isFolder: hasDir });
    });
  } catch (err) {
    bootText.textContent = "MapperDX Web 编辑器初始化失败";
    bootErr.textContent = String(err?.stack || err);
    console.error(err);
  }
}

void boot();
