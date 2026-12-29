import init, {
  AssetBundle,
  WebChartPlayer,
  register_hud_font,
  required_assets,
  required_sfx_assets,
} from "./pkg/mapperdx_web.js";

const ASSETS_BASE = "../../assets";
const RATES = [0.5, 0.75, 1.0, 1.25, 1.5];
const SPEEDS = [5.5, 6.5, 7.5, 8.5, 9.5];
const CENTERS = [
  { id: "off", label: "关" },
  { id: "combo", label: "连击" },
  { id: "achievement", label: "达成率" },
  { id: "dx", label: "DX分" },
];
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

const $ = (id) => document.getElementById(id);
const canvas = $("canvas");
const stage = $("stage");
const scrubber = $("scrubber");
const statusText = $("statusText");

let player = null;
let durationSec = 4;
let playheadSec = 0;
let isPlaying = false;
let playbackRate = 1.0;
let noteSpeed = 7.5;
let skinPreset = "dx";
let centerIdx = 0;
let showGrid = false;
let sfxEnabled = true;
let alphaEnabled = false;

// Web Audio API 时钟 + 响度归一化与街机打击音缓存
const SFX_TARGET_K_RMS = 10 ** (-13.5 / 20);
const SFX_LOOKAHEAD_SEC = 0.045;
const DEFAULT_BGM_VOLUME = 0.8;
const DEFAULT_SFX_VOLUME = 0.75;
let audioCtx = null;
let audioBuffer = null;
let audioSource = null;
let bgmGainNode = null;
let sfxBusGain = null;
let sfxLimiter = null;
let masterLimiter = null;
let clockBaseWall = 0;
let clockBaseSong = 0;
let sfxEvents = [];
let nextSfxIdx = 0;
let sfxDecodePromise = null;
const sfxRawMap = new Map();
const sfxBufferMap = new Map();
const sfxNormGainMap = new Map();
const activeSfxSources = new Set();
const assetCache = new Map();

function computeSfxNormGain(buffer) {
  const chCount = buffer.numberOfChannels;
  const frames = buffer.length;
  const sr = buffer.sampleRate;
  if (chCount === 0 || frames === 0 || sr <= 0) return 1.0;

  // ITU-R BS.1770-4 K 加权（高频搁架 + 高通）
  const k1 = Math.tan((Math.PI * 1681.974450955533) / sr);
  const vh = 10 ** (3.999843853973347 / 20);
  const vb = vh ** 0.4996667741545416;
  const q1 = 0.7071752369554196;
  const a01 = 1 + k1 / q1 + k1 * k1;
  const s1b0 = (vh + (vb * k1) / q1 + k1 * k1) / a01;
  const s1b1 = (2 * (k1 * k1 - vh)) / a01;
  const s1b2 = (vh - (vb * k1) / q1 + k1 * k1) / a01;
  const s1a1 = (2 * (k1 * k1 - 1)) / a01;
  const s1a2 = (1 - k1 / q1 + k1 * k1) / a01;

  const k2 = Math.tan((Math.PI * 38.13547087602444) / sr);
  const q2 = 0.5003270373238773;
  const a02 = 1 + k2 / q2 + k2 * k2;
  const s2b0 = 1 / a02;
  const s2b1 = -2 / a02;
  const s2b2 = 1 / a02;
  const s2a1 = (2 * (k2 * k2 - 1)) / a02;
  const s2a2 = (1 - k2 / q2 + k2 * k2) / a02;

  const power = new Float64Array(frames);
  let peak = 0;
  for (let c = 0; c < chCount; c++) {
    const data = buffer.getChannelData(c);
    let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
    let hx1 = 0, hx2 = 0, hy1 = 0, hy2 = 0;
    for (let i = 0; i < frames; i++) {
      const x0 = data[i];
      const ax = Math.abs(x0);
      if (ax > peak) peak = ax;
      const y0 = s1b0 * x0 + s1b1 * x1 + s1b2 * x2 - s1a1 * y1 - s1a2 * y2;
      x2 = x1; x1 = x0; y2 = y1; y1 = y0;
      const h0 = s2b0 * y0 + s2b1 * hx1 + s2b2 * hx2 - s2a1 * hy1 - s2a2 * hy2;
      hx2 = hx1; hx1 = y0; hy2 = hy1; hy1 = h0;
      power[i] += h0 * h0;
    }
  }
  if (peak <= 1e-6) return 1.0;

  const win = Math.max(1, Math.round(sr * 0.075));
  let sum = 0;
  let best = 0;
  for (let i = 0; i < frames; i++) {
    const p = power[i] / chCount;
    sum += p;
    if (i >= win) sum -= power[i - win] / chCount;
    if (i + 1 >= win && sum > best) best = sum;
  }
  const mean = frames < win ? sum / frames : best / win;
  const kRms = Math.sqrt(Math.max(0, mean));
  if (kRms <= 1e-6) return 1.0;
  return Math.min(Math.max(SFX_TARGET_K_RMS / kRms, 0.25), 2.0, 1.0 / peak);
}

function ensureAudioCtx() {
  if (!audioCtx) {
    audioCtx = new AudioContext();
    masterLimiter = audioCtx.createDynamicsCompressor();
    masterLimiter.threshold.value = -2;
    masterLimiter.knee.value = 4;
    masterLimiter.ratio.value = 12;
    masterLimiter.attack.value = 0.002;
    masterLimiter.release.value = 0.06;
    masterLimiter.connect(audioCtx.destination);

    sfxLimiter = audioCtx.createDynamicsCompressor();
    sfxLimiter.threshold.value = -6;
    sfxLimiter.knee.value = 6;
    sfxLimiter.ratio.value = 12;
    sfxLimiter.attack.value = 0.002;
    sfxLimiter.release.value = 0.08;
    sfxLimiter.connect(masterLimiter);

    sfxBusGain = audioCtx.createGain();
    sfxBusGain.gain.value = sfxEnabled ? DEFAULT_SFX_VOLUME : 0;
    sfxBusGain.connect(sfxLimiter);
  }
  if (audioCtx.state === "suspended") void audioCtx.resume();
  return audioCtx;
}

function formatTime(sec) {
  const s = Math.max(0, sec);
  const mins = Math.floor(s / 60);
  const rem = s - mins * 60;
  return `${String(mins).padStart(2, "0")}:${rem.toFixed(2).padStart(5, "0")}`;
}

function setStatus(msg) {
  statusText.textContent = msg;
}

async function fetchSkinBundle(skin) {
  if (assetCache.has(skin)) return assetCache.get(skin);
  const paths = required_assets(skin);
  const bundle = new AssetBundle();
  let loaded = 0;
  await Promise.all(
    paths.map(async (rel) => {
      try {
        const res = await fetch(`${ASSETS_BASE}/${rel}`);
        if (res.ok) {
          bundle.add(rel, new Uint8Array(await res.arrayBuffer()));
          loaded += 1;
        }
      } catch {
        // 忽略单个可选资源失败
      }
    }),
  );
  setStatus(`已加载 ${skin.toUpperCase()} 皮肤资源（${loaded}/${paths.length}）`);
  assetCache.set(skin, bundle);
  return bundle;
}

async function preloadBuiltinSfx() {
  const paths = required_sfx_assets();
  await Promise.all(
    paths.map(async (rel) => {
      try {
        const res = await fetch(`${ASSETS_BASE}/${rel}`);
        if (res.ok) {
          const key = SFX_KEY_BY_PATH[rel];
          if (key) sfxRawMap.set(key, await res.arrayBuffer());
        }
      } catch {
        // 忽略离线环境
      }
    }),
  );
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
        sfxNormGainMap.set(key, computeSfxNormGain(decoded));
      } catch {
        // ignore
      }
    }),
  ).finally(() => {
    sfxDecodePromise = null;
  });
  return sfxDecodePromise;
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

function flushSfxUpTo(sec) {
  if (!sfxEnabled || !audioCtx || !sfxBusGain || sfxBufferMap.size === 0) return;
  const rate = Math.max(0.25, playbackRate);
  const horizon = sec + SFX_LOOKAHEAD_SEC * rate;
  const nowAudio = audioCtx.currentTime;
  while (nextSfxIdx < sfxEvents.length && sfxEvents[nextSfxIdx][0] <= horizon) {
    const [evSec, kind, gainVal] = sfxEvents[nextSfxIdx++];
    if (sec - evSec > 0.05) continue;
    const buf = sfxBufferMap.get(kind);
    if (!buf) continue;
    const src = audioCtx.createBufferSource();
    const gain = audioCtx.createGain();
    src.buffer = buf;
    gain.gain.value = (gainVal ?? 0.85) * (sfxNormGainMap.get(kind) ?? 1.0);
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
  if (audioCtx && audioBuffer && audioSource) {
    return clockBaseSong + (audioCtx.currentTime - clockBaseWall) * playbackRate;
  }
  return clockBaseSong + ((performance.now() - clockBaseWall) / 1000) * playbackRate;
}

function startPlayback() {
  if (!player) return;
  if (playheadSec >= durationSec - 0.02) playheadSec = 0;
  stopAudioNode();
  isPlaying = true;
  $("btnPlay").textContent = "暂停";
  syncSfxCursor(playheadSec);

  if (sfxEnabled) {
    ensureAudioCtx();
    void decodeSfxBuffers();
  }

  if (audioBuffer) {
    const ctx = ensureAudioCtx();
    const src = ctx.createBufferSource();
    const gain = ctx.createGain();
    gain.gain.value = DEFAULT_BGM_VOLUME;
    src.buffer = audioBuffer;
    src.playbackRate.value = playbackRate;
    src.connect(gain);
    gain.connect(masterLimiter || ctx.destination);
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
}

function pausePlayback() {
  if (!isPlaying) return;
  playheadSec = Math.max(0, Math.min(durationSec, currentSongTime()));
  stopAudioNode();
  isPlaying = false;
  $("btnPlay").textContent = "播放";
}

function seekTo(sec) {
  playheadSec = Math.max(0, Math.min(durationSec, sec));
  syncSfxCursor(playheadSec);
  if (isPlaying) {
    startPlayback();
  } else {
    updateTimeUi(playheadSec);
    player?.render(playheadSec);
  }
}

function updateTimeUi(sec) {
  const clamped = Math.max(0, Math.min(durationSec, sec));
  scrubber.max = String(durationSec.toFixed(2));
  scrubber.value = String(clamped.toFixed(2));
  $("timeCur").textContent = formatTime(clamped);
  $("timeDur").textContent = formatTime(durationSec);
}

function applyChartInfo(jsonStr) {
  const info = JSON.parse(jsonStr);
  $("songTitle").textContent = info.title || "未命名谱面";
  $("songMeta").textContent = `${info.artist || "—"} · ${info.totalNotes} 物量`;
  durationSec = Math.max(info.durationSec || 4, audioBuffer ? audioBuffer.duration : 4);
  sfxEvents = JSON.parse(player.sfx_events_json());
  syncSfxCursor(playheadSec);

  const sel = $("selDiff");
  sel.innerHTML = "";
  for (const d of info.difficulties) {
    if (!d.hasChart && d.slot !== info.activeDifficulty) continue;
    const opt = document.createElement("option");
    opt.value = String(d.slot);
    opt.textContent = d.level ? `${d.label} ${d.level}` : d.label;
    opt.selected = d.slot === info.activeDifficulty;
    sel.appendChild(opt);
  }
  updateTimeUi(playheadSec);
  player?.render(playheadSec);
}

function syncCanvasSize() {
  if (!player) return;
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const rect = stage.getBoundingClientRect();
  const side = Math.max(64, Math.floor(Math.min(rect.width, rect.height) * dpr));
  if (canvas.width !== side || canvas.height !== side) {
    canvas.width = side;
    canvas.height = side;
    player.resize(side, side);
    player.render(playheadSec);
  }
}

async function decodeAndSetAudio(arrayBuffer) {
  const ctx = ensureAudioCtx();
  audioBuffer = await ctx.decodeAudioData(arrayBuffer);
  durationSec = Math.max(player.duration_sec(), audioBuffer.duration);
  updateTimeUi(playheadSec);
}

async function loadChartFilesBatch(entries) {
  if (!player || entries.length === 0) return;

  // 归一化相对路径（去掉公共根目录前缀）
  const normalized = entries.map(({ relPath, file }) => {
    const clean = (relPath || file.name).replace(/\\/g, "/").replace(/^\/+/, "");
    return { clean, base: file.name.toLowerCase(), file };
  });
  const firstSeg = normalized[0]?.clean.split("/")[0];
  const hasCommonRoot =
    normalized.length > 1 &&
    firstSeg &&
    normalized.every((x) => x.clean.startsWith(`${firstSeg}/`));
  const items = normalized.map((x) => ({
    ...x,
    rel: hasCommonRoot ? x.clean.slice(firstSeg.length + 1) : x.clean,
  }));

  // 1. 谱面文件（优先 maidata.txt）
  const chartItem =
    items.find((x) => x.base === "maidata.txt") ||
    items.find((x) => x.base.endsWith(".simai") || x.base.endsWith(".txt"));

  // 2. 音频文件（优先 track.mp3/ogg/wav/flac/m4a）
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

  // 3. 封面图片（优先 bg.png/jpg/jpeg/webp）
  let coverItem = null;
  for (const cand of COVER_CANDIDATES) {
    coverItem = items.find((x) => x.base === cand);
    if (coverItem) break;
  }
  if (!coverItem) {
    coverItem = items.find(
      (x) =>
        x.file.type.startsWith("image/") ||
        /\.(png|jpe?g|webp)$/.test(x.base),
    );
  }

  // 4. 其余图片作为 Alpha 自定义贴图自动注册
  const extraImages = items.filter(
    (x) =>
      x !== coverItem &&
      (x.file.type.startsWith("image/") || /\.(png|jpe?g|webp)$/.test(x.base)),
  );

  const summary = [];
  if (chartItem) {
    pausePlayback();
    playheadSec = 0;
    if (items.length > 1) {
      audioBuffer = null;
      player.clear_background();
      player.clear_custom_images();
    }
    applyChartInfo(player.load_maidata(await chartItem.file.text()));
    summary.push(`谱面 ${chartItem.file.name}`);
  }
  if (audioItem) {
    await decodeAndSetAudio(await audioItem.file.arrayBuffer());
    summary.push(`音频 ${audioItem.file.name}`);
  }
  if (coverItem) {
    player.set_background_bytes(new Uint8Array(await coverItem.file.arrayBuffer()));
    summary.push(`封面 ${coverItem.file.name}`);
  }
  for (const img of extraImages) {
    const bytes = new Uint8Array(await img.file.arrayBuffer());
    player.register_custom_image(img.rel, bytes);
  }
  if (extraImages.length > 0) {
    summary.push(`${extraImages.length} 张自定义贴图`);
  }

  player.render(playheadSec);
  if (summary.length > 0) {
    setStatus(`已自动加载：${summary.join(" · ")}`);
  }
}

/** 自动从 URL 目录或 maidata.txt 路径拉取谱面、音频与封面。 */
async function tryLoadFromUrl(chartParam, silentIfMissing = false) {
  if (!player || !chartParam) return false;
  const trimmed = chartParam.trim();
  const isFileUrl = /\.(txt|simai)(\?.*)?$/i.test(trimmed);
  const maidataUrl = isFileUrl ? trimmed : `${trimmed.replace(/\/+$/, "")}/maidata.txt`;
  const dirBase = maidataUrl.replace(/[^/]+$/, "");

  const res = await fetch(maidataUrl).catch(() => null);
  if (!res || !res.ok) {
    if (!silentIfMissing) setStatus(`未能加载谱面：${maidataUrl}`);
    return false;
  }

  pausePlayback();
  playheadSec = 0;
  audioBuffer = null;
  player.clear_background();
  player.clear_custom_images();

  const text = await res.text();
  applyChartInfo(player.load_maidata(text));

  const loaded = ["maidata.txt"];
  for (const name of COVER_CANDIDATES) {
    const r = await fetch(`${dirBase}${name}`).catch(() => null);
    if (r && r.ok) {
      player.set_background_bytes(new Uint8Array(await r.arrayBuffer()));
      loaded.push(name);
      break;
    }
  }
  for (const name of AUDIO_CANDIDATES) {
    const r = await fetch(`${dirBase}${name}`).catch(() => null);
    if (r && r.ok) {
      await decodeAndSetAudio(await r.arrayBuffer());
      loaded.push(name);
      break;
    }
  }

  player.render(playheadSec);
  setStatus(`已自动加载目录资产：${loaded.join(" · ")}`);
  return true;
}

/** 递归展开拖入的文件或文件夹（支持直接把整个谱面文件夹拖进浏览器）。 */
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

  const walkEntry = async (entry, prefix) => {
    if (!entry) return;
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      out.push({ relPath: prefix ? `${prefix}/${entry.name}` : entry.name, file });
    } else if (entry.isDirectory) {
      const reader = entry.createReader();
      const nextPrefix = prefix ? `${prefix}/${entry.name}` : entry.name;
      while (true) {
        const batch = await new Promise((resolve, reject) =>
          reader.readEntries(resolve, reject),
        );
        if (!batch || batch.length === 0) break;
        for (const child of batch) {
          await walkEntry(child, nextPrefix);
        }
      }
    }
  };

  for (const item of items) {
    const entry = item.webkitGetAsEntry?.();
    if (entry) await walkEntry(entry, "");
  }
  return out;
}

function frameLoop() {
  if (player && isPlaying) {
    const nowSec = currentSongTime();
    if (nowSec >= durationSec) {
      pausePlayback();
      playheadSec = durationSec;
    } else {
      playheadSec = nowSec;
      flushSfxUpTo(playheadSec);
    }
    updateTimeUi(playheadSec);
    player.render(playheadSec);
  }
  requestAnimationFrame(frameLoop);
}

async function bootstrap() {
  try {
    await init();

    const params = new URLSearchParams(window.location.search);
    if (params.get("skin")?.toLowerCase() === "sd") {
      skinPreset = "sd";
      $("btnSkin").textContent = "皮肤 SD";
    }

    // 并行自动加载项目内置皮肤、HUD 字体与街机打击音效
    const [bundle] = await Promise.all([
      fetchSkinBundle(skinPreset),
      preloadBuiltinSfx(),
      fetch(`${ASSETS_BASE}/fonts/XiaolaiMono-Regular.subset.ttf`)
        .then((r) => (r.ok ? r.arrayBuffer() : null))
        .then((buf) => {
          if (buf) register_hud_font(new Uint8Array(buf));
        })
        .catch(() => {}),
    ]);

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = stage.getBoundingClientRect();
    const side = Math.max(256, Math.floor(Math.min(rect.width, rect.height) * dpr));
    canvas.width = side;
    canvas.height = side;

    player = await WebChartPlayer.create(canvas, skinPreset, bundle);

    if (params.get("alpha") === "1") {
      alphaEnabled = true;
      $("btnAlpha").classList.add("active");
      player.set_alpha_syntax(true);
    }

    // 若提供 ?chart= 参数，自动拉取对应目录的 maidata.txt / 音频 / 封面
    const chartParam = params.get("chart");
    const autoLoaded = chartParam ? await tryLoadFromUrl(chartParam, false) : false;

    const diffParam = Number(params.get("diff"));
    if (autoLoaded && diffParam >= 1 && diffParam <= 7) {
      applyChartInfo(player.select_difficulty(diffParam));
    }

    player.render(0);
    if (!autoLoaded) {
      setStatus("就绪 · 拖入整个谱面文件夹或点击「打开目录」，按空格播放暂停");
    }
    requestAnimationFrame(frameLoop);
  } catch (err) {
    setStatus(`初始化失败：${err?.message || err}`);
    console.error(err);
  }
}

$("btnPlay").addEventListener("click", () => {
  if (isPlaying) pausePlayback();
  else startPlayback();
});
$("btnStop").addEventListener("click", () => {
  pausePlayback();
  seekTo(0);
});
scrubber.addEventListener("input", () => {
  seekTo(parseFloat(scrubber.value));
});
$("selDiff").addEventListener("change", (ev) => {
  if (!player) return;
  applyChartInfo(player.select_difficulty(Number(ev.target.value)));
});
$("btnRate").addEventListener("click", () => {
  playbackRate = RATES[(RATES.indexOf(playbackRate) + 1) % RATES.length];
  $("btnRate").textContent = `倍速 ${playbackRate.toFixed(2)}x`;
  if (isPlaying) startPlayback();
});
$("btnSpeed").addEventListener("click", () => {
  noteSpeed = SPEEDS[(SPEEDS.indexOf(noteSpeed) + 1) % SPEEDS.length];
  $("btnSpeed").textContent = `流速 ${noteSpeed.toFixed(1)}`;
  player?.set_note_speed(noteSpeed);
  player?.render(playheadSec);
});
$("btnSkin").addEventListener("click", async () => {
  if (!player) return;
  skinPreset = skinPreset === "dx" ? "sd" : "dx";
  $("btnSkin").textContent = `皮肤 ${skinPreset.toUpperCase()}`;
  const bundle = await fetchSkinBundle(skinPreset);
  player.set_skin(skinPreset, bundle);
  player.render(playheadSec);
});
$("btnCenter").addEventListener("click", () => {
  centerIdx = (centerIdx + 1) % CENTERS.length;
  const c = CENTERS[centerIdx];
  $("btnCenter").textContent = `中央 ${c.label}`;
  player?.set_center_display(c.id);
  player?.render(playheadSec);
});
$("btnGrid").addEventListener("click", () => {
  showGrid = !showGrid;
  $("btnGrid").classList.toggle("active", showGrid);
  player?.set_touch_grid(showGrid);
  player?.render(playheadSec);
});
$("btnSfx").addEventListener("click", () => {
  sfxEnabled = !sfxEnabled;
  $("btnSfx").classList.toggle("active", sfxEnabled);
  if (sfxBusGain) sfxBusGain.gain.value = sfxEnabled ? DEFAULT_SFX_VOLUME : 0;
  if (sfxEnabled && isPlaying) {
    ensureAudioCtx();
    void decodeSfxBuffers();
  }
});
$("btnAlpha").addEventListener("click", () => {
  if (!player) return;
  alphaEnabled = !alphaEnabled;
  $("btnAlpha").classList.toggle("active", alphaEnabled);
  applyChartInfo(player.set_alpha_syntax(alphaEnabled));
});

$("fileDir").addEventListener("change", async (e) => {
  const files = Array.from(e.target.files || []).map((file) => ({
    relPath: file.webkitRelativePath || file.name,
    file,
  }));
  await loadChartFilesBatch(files);
  e.target.value = "";
});
$("fileChart").addEventListener("change", async (e) => {
  const file = e.target.files?.[0];
  if (file) await loadChartFilesBatch([{ relPath: file.name, file }]);
  e.target.value = "";
});
$("fileAudio").addEventListener("change", async (e) => {
  const file = e.target.files?.[0];
  if (file) await loadChartFilesBatch([{ relPath: file.name, file }]);
  e.target.value = "";
});
$("fileCover").addEventListener("change", async (e) => {
  const file = e.target.files?.[0];
  if (file) await loadChartFilesBatch([{ relPath: file.name, file }]);
  e.target.value = "";
});

window.addEventListener("keydown", (ev) => {
  if (ev.code === "Space" && !/INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "")) {
    ev.preventDefault();
    if (isPlaying) pausePlayback();
    else startPlayback();
  }
});

for (const evName of ["dragenter", "dragover"]) {
  stage.addEventListener(evName, (e) => {
    e.preventDefault();
    stage.classList.add("dragover");
  });
}
for (const evName of ["dragleave", "drop"]) {
  stage.addEventListener(evName, (e) => {
    e.preventDefault();
    stage.classList.remove("dragover");
  });
}
stage.addEventListener("drop", async (e) => {
  const entries = await collectDroppedFiles(e.dataTransfer);
  await loadChartFilesBatch(entries);
});

new ResizeObserver(syncCanvasSize).observe(stage);
void bootstrap();
