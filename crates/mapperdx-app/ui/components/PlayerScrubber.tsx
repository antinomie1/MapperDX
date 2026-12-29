import { Canvas, signal, View } from "nsh";
import {
  durationSec,
  formatTimecode,
  loopRange,
  playheadSec,
  seekTo,
  settings,
  timelineMeta,
} from "../store";
import { canvasPalette } from "../theme";

/** 播放器下方精密播放进度条（Responder 指针捕获、A-B 循环高亮、音符密度微刻度与悬停预览）。 */
export function PlayerScrubber() {
  const widthSig = signal(480);
  const dragging = signal(false);
  const dragSec = signal(0);
  const dragOriginPageX = signal(0);
  const dragStartSec = signal(0);
  const hoverSec = signal<number | null>(null);
  let lastSeekMs = 0;

  const PAD = 8;

  const shownSec = () => (dragging() ? dragSec() : playheadSec());

  const xToSec = (x: number): number => {
    const dur = Math.max(0.1, durationSec());
    const usable = Math.max(1, widthSig() - PAD * 2);
    const frac = Math.max(0, Math.min(1, (x - PAD) / usable));
    return frac * dur;
  };

  const commitSeek = (sec: number, force = false) => {
    const dur = Math.max(0.1, durationSec());
    const clamped = Math.max(0, Math.min(dur, sec));
    dragSec.set(clamped);
    const now = Date.now();
    if (force || now - lastSeekMs >= 24) {
      lastSeekMs = now;
      void seekTo(clamped);
    }
  };

  return (
    <View
      class="h-8 w-full relative"
      onLayout={(ev) => {
        const w = ev?.bounds?.size?.width ?? 0;
        if (w > 4) widthSig.set(w);
      }}
      onStartShouldSetResponder={() => true}
      onMoveShouldSetResponder={() => true}
      onResponderGrant={(ev) => {
        const lx = ev?.locationX ?? 0;
        const sec = xToSec(lx);
        dragOriginPageX.set(ev?.pageX ?? lx);
        dragStartSec.set(sec);
        dragging.set(true);
        commitSeek(sec, true);
      }}
      onResponderMove={(ev) => {
        if (!dragging()) return;
        const dur = Math.max(0.1, durationSec());
        const usable = Math.max(1, widthSig() - PAD * 2);
        const dx = (ev?.pageX ?? 0) - dragOriginPageX();
        const next = dragStartSec() + (dx / usable) * dur;
        commitSeek(next, false);
      }}
      onResponderRelease={() => {
        if (dragging()) {
          const finalSec = dragSec();
          dragging.set(false);
          commitSeek(finalSec, true);
        }
      }}
      onResponderTerminate={() => {
        dragging.set(false);
      }}
      onMouseMove={(ev) => {
        const x = ev?.position?.x;
        if (typeof x === "number") {
          hoverSec.set(xToSec(x));
        }
      }}
      onMouseLeave={() => {
        hoverSec.set(null);
      }}
      onWheel={(ev) => {
        const dy = ev?.delta?.y ?? 0;
        const dx = ev?.delta?.x ?? 0;
        const delta = Math.abs(dx) > Math.abs(dy) ? dx : dy;
        if (Math.abs(delta) < 0.01) return;
        const step = ev?.modifiers?.shift ? 0.1 : 0.5;
        const dir = delta > 0 ? 1 : -1;
        void seekTo(playheadSec() + dir * step);
      }}
    >
      <Canvas
        class="absolute inset-0 pointer-events-none"
        draw={(cx, sz) => {
          const w = sz.width;
          const h = sz.height;
          if (w <= 8 || h <= 8) return;

          const pal = canvasPalette(settings().theme_id);
          const dur = Math.max(0.1, durationSec());
          const cur = shownSec();
          const hov = hoverSec();
          const loop = loopRange();
          const ticks = timelineMeta().noteTicks;

          const usable = Math.max(1, w - PAD * 2);
          const secToX = (s: number) => PAD + (Math.max(0, Math.min(dur, s)) / dur) * usable;

          const railH = 5;
          const cy = h * 0.62;
          const railY = cy - railH * 0.5;

          // 底槽
          cx.fillStyle = pal.scrollTrack;
          cx.beginPath();
          cx.roundRect(PAD, railY, usable, railH, 2.5);
          cx.fill();

          // 中性音符密度微刻度（Break 保留单点暖色提示）
          if (ticks && ticks.length > 0) {
            const step = Math.max(1, Math.floor(ticks.length / 200));
            for (let i = 0; i < ticks.length; i += step) {
              const tx = secToX(ticks[i][0]);
              const kind = ticks[i][1];
              cx.fillStyle = kind >= 3.5 ? pal.noteBreak : pal.noteTick;
              cx.fillRect(tx - 0.5, railY + 0.5, 1, railH - 1);
            }
          }

          // A-B 循环区间
          if (loop && loop[1] > loop[0] + 0.05) {
            const xa = secToX(loop[0]);
            const xb = secToX(loop[1]);
            cx.fillStyle = pal.loopFill;
            cx.fillRect(xa, railY - 2, Math.max(3, xb - xa), railH + 4);
            cx.strokeStyle = pal.loopEdge;
            cx.lineWidth = 1;
            cx.strokeRect(xa, railY - 2, Math.max(3, xb - xa), railH + 4);
          }

          // 已播放填充条（中性高对比色）
          const thumbX = secToX(cur);
          const fillW = Math.max(0, thumbX - PAD);
          if (fillW > 0.5) {
            cx.fillStyle = pal.accent;
            cx.beginPath();
            cx.roundRect(PAD, railY, Math.min(usable, fillW), railH, 2.5);
            cx.fill();
          }

          // 悬停预览线与标签
          if (hov !== null && !dragging()) {
            const hx = secToX(hov);
            cx.strokeStyle = pal.hoverLine;
            cx.lineWidth = 1;
            cx.beginPath();
            cx.moveTo(hx, railY - 3);
            cx.lineTo(hx, railY + railH + 3);
            cx.stroke();

            const label = formatTimecode(hov);
            const boxW = 54;
            const boxH = 15;
            const px = Math.max(2, Math.min(w - boxW - 2, hx - boxW * 0.5));
            const py = 0;
            cx.fillStyle = pal.surfaceElevated;
            cx.strokeStyle = pal.border;
            cx.lineWidth = 1;
            cx.beginPath();
            cx.roundRect(px, py, boxW, boxH, 4);
            cx.fill();
            cx.stroke();
            cx.fillStyle = pal.text;
            cx.font = "11px monospace";
            cx.fillText(label, px + 6, py + 11);
          }

          // 精密滑块圆钮（干净中性高对比，无突兀色彩）
          const active = dragging() || hov !== null;
          const r = dragging() ? 7 : active ? 6.5 : 5.5;
          cx.fillStyle = pal.primary;
          cx.strokeStyle = pal.surfaceElevated;
          cx.lineWidth = 1.75;
          cx.beginPath();
          cx.arc(thumbX, cy, r, 0, Math.PI * 2);
          cx.fill();
          cx.stroke();
        }}
      />
    </View>
  );
}
