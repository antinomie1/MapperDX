import { Canvas, computed, effect, signal, View } from "nsh";
import { t } from "../i18n";
import {
  bookmarks,
  durationSec,
  formatTimecode,
  isPlaying,
  jumpEditorToTime,
  loopRange,
  playheadSec,
  seekTo,
  settings,
  timelineMeta,
  timelineViewStart,
  timelineZoom,
  waveform,
} from "../store";
import { canvasPalette } from "../theme";

const MIN_ZOOM = 1;
const MAX_ZOOM = 32;

/**
 * 全新波形时间轴：
 * - 修复原布局宽度读取 bug（正确读取 `ev.bounds.size.width`）
 * - 主波形区与底栏缩略滚动条均采用 Responder 指针捕获（拖动移出边缘绝不中断）
 * - 支持滚轮平移、Ctrl+滚轮以鼠标为中心平滑缩放、BPM 节拍网格、音符彩标、书签与 A-B 循环区间
 */
export function TimelineCanvas() {
  const widthSig = signal(640);

  // 主波形区拖拽寻址状态
  const scrubbing = signal(false);
  const scrubSec = signal(0);
  const scrubOriginPageX = signal(0);
  const scrubStartSec = signal(0);
  const hoverX = signal<number | null>(null);
  let lastSeekMs = 0;

  // 底部全景缩略滚动条拖拽状态
  const draggingScroll = signal(false);
  const scrollOriginPageX = signal(0);
  const scrollStartView = signal(0);

  const viewWindow = computed(() => {
    const dur = Math.max(1, durationSec());
    const zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, timelineZoom()));
    const windowSec = dur / zoom;
    const maxStart = Math.max(0, dur - windowSec);
    const start = Math.max(0, Math.min(maxStart, timelineViewStart()));
    return { dur, zoom, windowSec, maxStart, start };
  });

  // 播放期间平滑翻页跟随播放头
  effect(() => {
    const playing = isPlaying();
    const cur = playheadSec();
    const { zoom, windowSec, maxStart, start } = viewWindow();
    if (zoom <= 1.01) {
      if (timelineViewStart() !== 0) timelineViewStart.set(0);
      return;
    }
    if (draggingScroll() || scrubbing()) return;
    if (playing && (cur < start || cur > start + windowSec * 0.92)) {
      const target = Math.max(0, Math.min(maxStart, cur - windowSec * 0.12));
      timelineViewStart.set(target);
    }
  });

  const shownPlayhead = () => (scrubbing() ? scrubSec() : playheadSec());

  const xToTime = (x: number): number => {
    const w = Math.max(1, widthSig());
    const { start, windowSec, dur } = viewWindow();
    const frac = Math.max(0, Math.min(1, x / w));
    return Math.max(0, Math.min(dur, start + frac * windowSec));
  };

  const commitSeek = (sec: number, force = false) => {
    const dur = Math.max(0.1, durationSec());
    const clamped = Math.max(0, Math.min(dur, sec));
    scrubSec.set(clamped);
    const now = Date.now();
    if (force || now - lastSeekMs >= 24) {
      lastSeekMs = now;
      void seekTo(clamped);
    }
  };

  const thumbGeometry = () => {
    const w = Math.max(1, widthSig());
    const padX = 4;
    const trackW = Math.max(1, w - padX * 2);
    const { dur, windowSec, maxStart, start } = viewWindow();
    const ratio = Math.min(1, windowSec / dur);
    const thumbW = Math.max(36, Math.min(trackW, trackW * ratio));
    const travel = Math.max(0, trackW - thumbW);
    const thumbX = padX + (maxStart > 1e-4 ? (start / maxStart) * travel : 0);
    return { w, padX, trackW, thumbW, thumbX, travel, maxStart, windowSec, dur };
  };

  const zoomAt = (factor: number, anchorX: number) => {
    const w = Math.max(1, widthSig());
    const { dur, zoom, windowSec, start } = viewWindow();
    const nextZoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Number((zoom * factor).toFixed(3))));
    const anchorFrac = Math.max(0, Math.min(1, anchorX / w));
    const anchorSec = start + anchorFrac * windowSec;
    const nextWindow = dur / nextZoom;
    const nextMaxStart = Math.max(0, dur - nextWindow);
    const nextStart = Math.max(0, Math.min(nextMaxStart, anchorSec - anchorFrac * nextWindow));
    timelineZoom.set(nextZoom);
    timelineViewStart.set(nextStart);
  };

  return (
    <View
      class="flex-1 min-h-[128px] flex-col bg-background"
      onLayout={(ev) => {
        const w = ev?.bounds?.size?.width ?? 0;
        if (w > 4) widthSig.set(w);
      }}
    >
      {/* 主波形、节拍网格、音符刻度与标尺区 */}
      <View
        class="flex-1 min-h-0 relative"
        onStartShouldSetResponder={() => true}
        onMoveShouldSetResponder={() => true}
        onResponderGrant={(ev) => {
          const lx = ev?.locationX ?? 0;
          const sec = xToTime(lx);
          scrubOriginPageX.set(ev?.pageX ?? lx);
          scrubStartSec.set(sec);
          scrubbing.set(true);
          commitSeek(sec, true);
          if (ev?.modifiers?.shift) {
            void jumpEditorToTime(sec);
          }
        }}
        onResponderMove={(ev) => {
          if (!scrubbing()) return;
          const w = Math.max(1, widthSig());
          const { windowSec } = viewWindow();
          const dx = (ev?.pageX ?? 0) - scrubOriginPageX();
          commitSeek(scrubStartSec() + (dx / w) * windowSec, false);
        }}
        onResponderRelease={() => {
          if (scrubbing()) {
            const finalSec = scrubSec();
            scrubbing.set(false);
            commitSeek(finalSec, true);
          }
        }}
        onResponderTerminate={() => {
          scrubbing.set(false);
        }}
        onMouseMove={(ev) => {
          const x = ev?.position?.x;
          if (typeof x === "number") hoverX.set(x);
        }}
        onMouseLeave={() => {
          hoverX.set(null);
        }}
        onWheel={(ev) => {
          const dy = ev?.delta?.y ?? 0;
          const dx = ev?.delta?.x ?? 0;
          const anchor = ev?.position?.x ?? widthSig() * 0.5;
          if (ev?.modifiers?.ctrl || ev?.modifiers?.meta) {
            if (Math.abs(dy) > 0.01) {
              zoomAt(dy < 0 ? 1.28 : 1 / 1.28, anchor);
            }
            return;
          }
          const delta = Math.abs(dx) > Math.abs(dy) ? dx : dy;
          if (Math.abs(delta) < 0.01) return;
          const { zoom, windowSec, maxStart, start } = viewWindow();
          if (zoom > 1.01) {
            const step = windowSec * 0.14 * (delta > 0 ? 1 : -1);
            timelineViewStart.set(Math.max(0, Math.min(maxStart, start + step)));
          } else {
            const step = ev?.modifiers?.shift ? 0.15 : 0.6;
            void seekTo(playheadSec() + (delta > 0 ? step : -step));
          }
        }}
      >
        <Canvas
          class="absolute inset-0 pointer-events-none"
          draw={(cx, sz) => {
            const w = sz.width;
            const h = sz.height;
            if (w <= 4 || h <= 4) return;

            const pal = canvasPalette(settings().theme_id);
            const wf = waveform();
            const meta = timelineMeta();
            const loop = loopRange();
            const bms = bookmarks();
            const { start: viewStart, windowSec, dur } = viewWindow();
            const viewEnd = viewStart + windowSec;
            const noAudioMsg = t("dock.noAudio");

            const timeToX = (sec: number) =>
              ((sec - viewStart) / Math.max(1e-4, windowSec)) * w;

            cx.fillStyle = pal.bg;
            cx.fillRect(0, 0, w, h);

            const rulerH = 26;
            const noteStripH = 14;
            const waveY = rulerH;
            const waveH = Math.max(24, h - rulerH - noteStripH);
            const midY = waveY + waveH * 0.5;
            const noteStripY = h - noteStripH;

            // 1. BPM 节拍网格（主小节线 + 四分拍细分线）
            const bpmPts = meta.bpmPoints && meta.bpmPoints.length > 0
              ? meta.bpmPoints
              : [[meta.firstOffsetSec || 0, 120]];
            for (let bi = 0; bi < bpmPts.length; bi++) {
              const segStart = bpmPts[bi][0];
              const bpm = Math.max(20, Math.min(999, bpmPts[bi][1] || 120));
              const segEnd = bi + 1 < bpmPts.length ? bpmPts[bi + 1][0] : dur;
              if (segEnd < viewStart || segStart > viewEnd) continue;
              const beatSec = 60 / bpm;
              const pxPerBeat = (beatSec / Math.max(1e-4, windowSec)) * w;
              const stride = pxPerBeat < 10 ? 4 : pxPerBeat < 22 ? 2 : 1;
              const firstIdx = Math.max(0, Math.floor((viewStart - segStart) / beatSec));
              const lastIdx = Math.ceil((Math.min(segEnd, viewEnd) - segStart) / beatSec);
              let drawn = 0;
              for (let k = firstIdx; k <= lastIdx && drawn < 400; k += stride) {
                const bt = segStart + k * beatSec;
                if (bt < viewStart - 1e-4 || bt > viewEnd + 1e-4) continue;
                const x = timeToX(bt);
                const isBar = k % 4 === 0;
                cx.strokeStyle = isBar ? pal.gridBar : pal.gridBeat;
                cx.lineWidth = isBar ? 1 : 0.75;
                cx.beginPath();
                cx.moveTo(x, rulerH);
                cx.lineTo(x, h);
                cx.stroke();
                drawn++;
              }
            }

            // 中轴线
            cx.strokeStyle = pal.axis;
            cx.lineWidth = 1;
            cx.beginPath();
            cx.moveTo(0, midY);
            cx.lineTo(w, midY);
            cx.stroke();

            // 2. 连续抗锯齿波形包络
            if (wf && wf.peaks.length > 0) {
              const cols = Math.max(64, Math.min(960, Math.ceil(w / 1.5)));
              const colW = w / cols;
              const maxAmp = Math.max(10, waveH * 0.5 - 6) * 0.84;
              const totalPeaks = wf.peaks.length;
              const wfDur = Math.max(1e-4, wf.durationSec);

              const topPts: [number, number][] = [];
              const botPts: [number, number][] = [];
              const rmsTop: [number, number][] = [];
              const rmsBot: [number, number][] = [];

              for (let c = 0; c < cols; c++) {
                const t0 = viewStart + (c / cols) * windowSec;
                const t1 = viewStart + ((c + 1) / cols) * windowSec;
                const i0 = Math.max(0, Math.min(totalPeaks - 1, Math.floor((t0 / wfDur) * totalPeaks)));
                const i1 = Math.max(i0 + 1, Math.min(totalPeaks, Math.ceil((t1 / wfDur) * totalPeaks)));
                let mn = 0;
                let mx = 0;
                let rmsSum = 0;
                for (let i = i0; i < i1; i++) {
                  const pk = wf.peaks[i];
                  if (pk[0] < mn) mn = pk[0];
                  if (pk[1] > mx) mx = pk[1];
                  rmsSum += pk[2];
                }
                const rms = rmsSum / Math.max(1, i1 - i0);
                const x = (c + 0.5) * colW;
                let yt = midY - mx * maxAmp;
                let yb = midY - mn * maxAmp;
                if (yb - yt < 1.2) {
                  yt = midY - 0.6;
                  yb = midY + 0.6;
                }
                topPts.push([x, yt]);
                botPts.push([x, yb]);
                const rAmp = Math.max(0.5, rms * maxAmp);
                rmsTop.push([x, midY - rAmp]);
                rmsBot.push([x, midY + rAmp]);
              }

              cx.fillStyle = pal.waveFill;
              cx.beginPath();
              cx.moveTo(topPts[0][0], topPts[0][1]);
              for (let i = 1; i < topPts.length; i++) cx.lineTo(topPts[i][0], topPts[i][1]);
              for (let i = botPts.length - 1; i >= 0; i--) cx.lineTo(botPts[i][0], botPts[i][1]);
              cx.closePath();
              cx.fill();

              cx.fillStyle = pal.waveCore;
              cx.beginPath();
              cx.moveTo(rmsTop[0][0], rmsTop[0][1]);
              for (let i = 1; i < rmsTop.length; i++) cx.lineTo(rmsTop[i][0], rmsTop[i][1]);
              for (let i = rmsBot.length - 1; i >= 0; i--) cx.lineTo(rmsBot[i][0], rmsBot[i][1]);
              cx.closePath();
              cx.fill();

              cx.strokeStyle = pal.waveEdge;
              cx.lineWidth = 1;
              cx.beginPath();
              cx.moveTo(topPts[0][0], topPts[0][1]);
              for (let i = 1; i < topPts.length; i++) cx.lineTo(topPts[i][0], topPts[i][1]);
              cx.stroke();

              cx.beginPath();
              cx.moveTo(botPts[0][0], botPts[0][1]);
              for (let i = 1; i < botPts.length; i++) cx.lineTo(botPts[i][0], botPts[i][1]);
              cx.stroke();
            } else {
              cx.fillStyle = pal.muted;
              cx.font = "13px sans-serif";
              cx.fillText(noAudioMsg, 14, midY + 5);
            }

            // 3. 底部中性音符刻度带（仅 Break 保留单点暖色提示，告别五颜六色）
            cx.fillStyle = pal.surface;
            cx.fillRect(0, noteStripY, w, noteStripH);
            cx.strokeStyle = pal.border;
            cx.lineWidth = 1;
            cx.beginPath();
            cx.moveTo(0, noteStripY);
            cx.lineTo(w, noteStripY);
            cx.stroke();

            const ticks = meta.noteTicks;
            if (ticks && ticks.length > 0) {
              for (let i = 0; i < ticks.length; i++) {
                const nt = ticks[i][0];
                if (nt < viewStart || nt > viewEnd) continue;
                const x = timeToX(nt);
                const kind = ticks[i][1];
                const isBreak = kind >= 3.5;
                cx.fillStyle = isBreak ? pal.noteBreak : pal.noteTick;
                cx.fillRect(x - 1, noteStripY + (isBreak ? 2 : 3.5), 2, noteStripH - (isBreak ? 4 : 7));
              }
            }

            // 4. 顶部时间标尺
            cx.fillStyle = pal.surface;
            cx.fillRect(0, 0, w, rulerH);
            cx.strokeStyle = pal.border;
            cx.lineWidth = 1;
            cx.beginPath();
            cx.moveTo(0, rulerH);
            cx.lineTo(w, rulerH);
            cx.stroke();

            const niceSteps = [0.25, 0.5, 1, 2, 5, 10, 15, 30, 60];
            const minSecPerTick = (72 / Math.max(1, w)) * windowSec;
            let stepSec = 60;
            for (let i = 0; i < niceSteps.length; i++) {
              if (niceSteps[i] >= minSecPerTick) {
                stepSec = niceSteps[i];
                break;
              }
            }
            const firstTick = Math.floor(viewStart / stepSec) * stepSec;
            cx.font = "12px monospace";
            for (let tick = firstTick; tick <= viewEnd + 1e-3; tick += stepSec) {
              if (tick < -1e-4) continue;
              const x = timeToX(tick);
              if (x >= -2 && x <= w + 2) {
                cx.strokeStyle = pal.border;
                cx.beginPath();
                cx.moveTo(x, rulerH - 7);
                cx.lineTo(x, rulerH);
                cx.stroke();
                cx.fillStyle = pal.muted;
                const label = stepSec < 1 ? `${tick.toFixed(2)}s` : `${tick.toFixed(1)}s`;
                cx.fillText(label, x + 5, 17);
              }
            }

            // 5. 书签旗标
            if (bms && bms.length > 0) {
              for (let i = 0; i < bms.length; i++) {
                const bx = timeToX(bms[i].timeSec);
                if (bx < 0 || bx > w) continue;
                cx.strokeStyle = pal.bookmark;
                cx.lineWidth = 1;
                cx.beginPath();
                cx.moveTo(bx, rulerH);
                cx.lineTo(bx, noteStripY);
                cx.stroke();
                const tagW = Math.min(88, bms[i].title.length * 8 + 10);
                cx.fillStyle = pal.surfaceElevated;
                cx.strokeStyle = pal.border;
                cx.lineWidth = 1;
                cx.beginPath();
                cx.roundRect(bx + 2, 4, tagW, 17, 4);
                cx.fill();
                cx.stroke();
                cx.fillStyle = pal.text;
                cx.font = "11px sans-serif";
                cx.fillText(bms[i].title.slice(0, 10), bx + 7, 16);
              }
            }

            // 6. A-B 循环区间
            if (loop && loop[1] > loop[0] + 0.05) {
              const xa = Math.max(0, Math.min(w, timeToX(loop[0])));
              const xb = Math.max(0, Math.min(w, timeToX(loop[1])));
              if (xb > xa + 1) {
                cx.fillStyle = pal.loopFill;
                cx.fillRect(xa, rulerH, xb - xa, h - rulerH);
                cx.strokeStyle = pal.loopEdge;
                cx.lineWidth = 1.5;
                cx.beginPath();
                cx.moveTo(xa, rulerH);
                cx.lineTo(xa, h);
                cx.moveTo(xb, rulerH);
                cx.lineTo(xb, h);
                cx.stroke();
              }
            }
          }}
        />

        {/* 前景层：悬停准星 + 丝滑播放头 */}
        <Canvas
          class="absolute inset-0 pointer-events-none"
          draw={(cx, sz) => {
            const w = sz.width;
            const h = sz.height;
            if (w <= 4 || h <= 4) return;
            const pal = canvasPalette(settings().theme_id);
            const { start: viewStart, windowSec } = viewWindow();

            // 悬停预览线
            const hx = hoverX();
            if (hx !== null && hx >= 0 && hx <= w && !scrubbing()) {
              const hSec = viewStart + (hx / w) * windowSec;
              cx.strokeStyle = pal.hoverLine;
              cx.lineWidth = 1;
              cx.beginPath();
              cx.moveTo(hx, 26);
              cx.lineTo(hx, h);
              cx.stroke();

              const label = formatTimecode(hSec);
              const bw = 58;
              const px = Math.max(4, Math.min(w - bw - 4, hx - bw * 0.5));
              cx.fillStyle = pal.surfaceElevated;
              cx.strokeStyle = pal.border;
              cx.lineWidth = 1;
              cx.beginPath();
              cx.roundRect(px, 4, bw, 18, 4);
              cx.fill();
              cx.stroke();
              cx.fillStyle = pal.text;
              cx.font = "11px monospace";
              cx.fillText(label, px + 7, 17);
            }

            // 播放头针与标尺底缘水滴指针（不遮挡 0.0s 标尺文字）
            const cur = shownPlayhead();
            const x = ((cur - viewStart) / Math.max(1e-4, windowSec)) * w;
            if (x < -8 || x > w + 8) return;

            cx.strokeStyle = pal.playhead;
            cx.lineWidth = 2;
            cx.beginPath();
            cx.moveTo(x, 22);
            cx.lineTo(x, h);
            cx.stroke();

            cx.fillStyle = pal.playhead;
            cx.beginPath();
            cx.moveTo(x - 5.5, 18);
            cx.lineTo(x + 5.5, 18);
            cx.lineTo(x, 26);
            cx.closePath();
            cx.fill();
          }}
        />
      </View>

      {/* 底部全景缩略导航滚动条（Responder 捕获，拖离轨道绝不断连） */}
      <View
        class="h-6 border-t border-border bg-card relative"
        onStartShouldSetResponder={() => true}
        onMoveShouldSetResponder={() => true}
        onResponderGrant={(ev) => {
          const lx = ev?.locationX ?? 0;
          const { padX, trackW, thumbX, thumbW, travel, maxStart, windowSec, dur } =
            thumbGeometry();
          if (maxStart <= 1e-4) {
            // 1x 缩放时点击全景条可直接跳转播放头
            const frac = Math.max(0, Math.min(1, (lx - padX) / trackW));
            void seekTo(frac * dur);
            return;
          }
          if (lx < thumbX || lx > thumbX + thumbW) {
            const targetFrac = Math.max(0, Math.min(1, (lx - padX - thumbW * 0.5) / Math.max(1, travel)));
            const nextStart = Math.max(0, Math.min(maxStart, targetFrac * maxStart));
            timelineViewStart.set(nextStart);
            scrollStartView.set(nextStart);
          } else {
            scrollStartView.set(timelineViewStart());
          }
          scrollOriginPageX.set(ev?.pageX ?? lx);
          draggingScroll.set(true);
          void windowSec;
        }}
        onResponderMove={(ev) => {
          if (!draggingScroll()) return;
          const { travel, maxStart } = thumbGeometry();
          if (travel <= 0.5 || maxStart <= 1e-4) return;
          const dx = (ev?.pageX ?? 0) - scrollOriginPageX();
          const next = Math.max(0, Math.min(maxStart, scrollStartView() + (dx / travel) * maxStart));
          timelineViewStart.set(next);
        }}
        onResponderRelease={() => draggingScroll.set(false)}
        onResponderTerminate={() => draggingScroll.set(false)}
        onWheel={(ev) => {
          const dy = ev?.delta?.y ?? 0;
          const dx = ev?.delta?.x ?? 0;
          const delta = Math.abs(dx) > Math.abs(dy) ? dx : dy;
          if (Math.abs(delta) < 0.01) return;
          const { windowSec, maxStart, start } = viewWindow();
          if (maxStart > 1e-4) {
            timelineViewStart.set(
              Math.max(0, Math.min(maxStart, start + windowSec * 0.16 * (delta > 0 ? 1 : -1))),
            );
          }
        }}
      >
        <Canvas
          class="absolute inset-0 pointer-events-none"
          draw={(cx, sz) => {
            const w = sz.width;
            const h = sz.height;
            if (w <= 8 || h <= 4) return;
            const pal = canvasPalette(settings().theme_id);
            const wf = waveform();
            const loop = loopRange();
            const { padX, trackW, thumbX, thumbW, dur } = thumbGeometry();

            cx.fillStyle = pal.scrollTrack;
            cx.fillRect(0, 0, w, h);

            // 全景迷你波形预览
            if (wf && wf.peaks.length > 0) {
              const cols = Math.min(180, Math.max(40, Math.floor(trackW / 3)));
              const midY = h * 0.5;
              const amp = Math.max(3, h * 0.34);
              cx.fillStyle = pal.waveFill;
              for (let c = 0; c < cols; c++) {
                const idx = Math.min(wf.peaks.length - 1, Math.floor((c / cols) * wf.peaks.length));
                const pk = wf.peaks[idx];
                const top = midY - pk[1] * amp;
                const bot = midY - pk[0] * amp;
                const x = padX + (c / cols) * trackW;
                cx.fillRect(x, top, Math.max(1.5, trackW / cols - 0.5), Math.max(1, bot - top));
              }
            }

            // 全景 A-B 循环区间标记
            if (loop && loop[1] > loop[0] + 0.05) {
              const la = padX + (loop[0] / dur) * trackW;
              const lb = padX + (loop[1] / dur) * trackW;
              cx.fillStyle = pal.loopFill;
              cx.fillRect(la, 2, Math.max(2, lb - la), h - 4);
            }

            // 全景播放头小竖线
            const phX = padX + (Math.max(0, Math.min(dur, shownPlayhead())) / dur) * trackW;
            cx.fillStyle = pal.playhead;
            cx.fillRect(phX - 1, 2, 2, h - 4);

            // 视口滑块框（克制 4px 圆角中性边框）
            const padY = 3;
            const barH = Math.max(8, h - padY * 2);
            const clampedX = Math.max(padX, Math.min(w - padX - thumbW, thumbX));
            cx.fillStyle = draggingScroll() ? pal.accentSoft : pal.scrollFill;
            cx.strokeStyle = draggingScroll() ? pal.scrollHandleActive : pal.scrollHandle;
            cx.lineWidth = 1.25;
            cx.beginPath();
            cx.roundRect(clampedX, padY, thumbW, barH, 4);
            cx.fill();
            cx.stroke();
          }}
        />
      </View>
    </View>
  );
}
