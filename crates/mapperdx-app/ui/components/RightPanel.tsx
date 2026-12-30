import { Canvas, computed, gpuView, nativeComponent, Scroll, signal, Text, View } from "nsh";
import { Button, ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { t } from "../i18n";
import {
  durationSec,
  formatTimecode,
  inspectorTab,
  isPlaying,
  isWeb,
  jumpToLineAndTime,
  muriReport,
  patchSettings,
  playheadSec,
  runMuriCheck,
  settings,
  showInspector,
  stats,
  stepBeat,
  stopPlay,
  togglePlay,
} from "../store";
import { canvasPalette } from "../theme";
import type { CenterDisplayMode } from "../types";
import { PlayerScrubber } from "./PlayerScrubber";
import {
  ActionButton,
  CycleButton,
  IconButton,
  SectionHeader,
  SurfaceCard,
  TabBar,
  ToggleButton,
} from "./Primitives";

const ChartPlayer = isWeb
  ? nativeComponent("mapperdx/player", { props: [] })
  : gpuView("mapperdx/player", { props: [] });

const RATES = [0.5, 0.75, 1.0, 1.25, 1.5];
const SPEEDS = [5.5, 6.5, 7.5, 8.5, 9.5];
const CENTERS: CenterDisplayMode[] = ["Off", "Combo", "Achievement", "DxScore"];

function nextInList<T>(list: T[], cur: T): T {
  const idx = list.indexOf(cur);
  return list[(idx + 1) % list.length];
}

function centerLabel(mode: CenterDisplayMode): string {
  if (mode === "Combo") return t("player.center.combo");
  if (mode === "Achievement") return t("player.center.acc");
  if (mode === "DxScore") return t("player.center.dx");
  return t("player.center.off");
}

function muriKindLabel(kind: string): string {
  return t(`muri.kind.${kind}`);
}

function DensityChart() {
  return (
    <Canvas
      class="h-24 w-full rounded-[8px] border border-border bg-background"
      draw={(cx, sz) => {
        const w = sz.width;
        const h = sz.height;
        if (w <= 4 || h <= 4) return;
        const pal = canvasPalette(settings().theme_id);
        const buckets = stats().density_buckets;

        cx.fillStyle = pal.bg;
        cx.fillRect(0, 0, w, h);

        if (!buckets || buckets.length === 0) return;

        const padX = 8;
        const padY = 10;
        const innerW = Math.max(1, w - padX * 2);
        const innerH = Math.max(1, h - padY * 2);
        const baseY = h - padY;

        let maxTotal = 1;
        for (let i = 0; i < buckets.length; i++) {
          const val = Number(buckets[i].total ?? 0);
          if (val > maxTotal) maxTotal = val;
        }

        // 参考底线与中线
        cx.strokeStyle = pal.axis;
        cx.lineWidth = 1;
        cx.beginPath();
        cx.moveTo(padX, baseY);
        cx.lineTo(w - padX, baseY);
        cx.stroke();

        cx.strokeStyle = pal.gridBeat;
        cx.beginPath();
        cx.moveTo(padX, padY + innerH * 0.5);
        cx.lineTo(w - padX, padY + innerH * 0.5);
        cx.stroke();

        const n = buckets.length;
        const pts: [number, number][] = [];
        for (let i = 0; i < n; i++) {
          const val = Math.max(0, Number(buckets[i].total ?? 0));
          const x = n === 1 ? padX + innerW * 0.5 : padX + (i / (n - 1)) * innerW;
          const y = baseY - (val / maxTotal) * innerH;
          pts.push([x, y]);
        }

        // 柔和面积填充
        cx.fillStyle = pal.waveCore;
        cx.beginPath();
        cx.moveTo(pts[0][0], baseY);
        cx.lineTo(pts[0][0], pts[0][1]);
        for (let i = 1; i < pts.length; i++) {
          const prev = pts[i - 1];
          const cur = pts[i];
          const mx = (prev[0] + cur[0]) * 0.5;
          cx.bezierCurveTo(mx, prev[1], mx, cur[1], cur[0], cur[1]);
        }
        cx.lineTo(pts[pts.length - 1][0], baseY);
        cx.closePath();
        cx.fill();

        // 平滑密度主曲线
        cx.strokeStyle = pal.waveEdge;
        cx.lineWidth = 1.6;
        cx.lineJoin = "round";
        cx.beginPath();
        cx.moveTo(pts[0][0], pts[0][1]);
        for (let i = 1; i < pts.length; i++) {
          const prev = pts[i - 1];
          const cur = pts[i];
          const mx = (prev[0] + cur[0]) * 0.5;
          cx.bezierCurveTo(mx, prev[1], mx, cur[1], cur[0], cur[1]);
        }
        cx.stroke();

        // 峰值标签
        cx.fillStyle = pal.muted;
        cx.font = "10px monospace";
        cx.fillText(`${maxTotal}`, padX + 2, padY + 9);
      }}
    />
  );
}

function StatsTab() {
  const st = () => stats();
  const total = () => Math.max(1, st().total_notes);
  const rows = () => [
    { label: t("stats.tap"), count: st().tap_count },
    { label: t("stats.hold"), count: st().hold_count },
    { label: t("stats.slide"), count: st().slide_count },
    { label: t("stats.touch"), count: st().touch_count + st().touch_hold_count },
    { label: t("stats.break"), count: st().break_count },
    { label: t("stats.ex"), count: st().ex_count },
  ];

  return (
    <Scroll class="flex-1 min-h-0 bg-card">
      <View class="p-3 flex-col gap-3">
        <View class="flex-row gap-2">
          <View class="flex-1 p-2.5 rounded-[8px] bg-background border border-border flex-col gap-0.5">
            <Text class="text-[12px] text-muted-foreground">{t("stats.total")}</Text>
            <Text class="text-[17px] font-semibold font-mono text-foreground">
              {String(st().total_notes)}
            </Text>
          </View>
          <View class="flex-1 p-2.5 rounded-[8px] bg-background border border-border flex-col gap-0.5">
            <Text class="text-[12px] text-muted-foreground">{t("stats.dxScore")}</Text>
            <Text class="text-[17px] font-semibold font-mono text-foreground">
              {String(st().max_dx_score)}
            </Text>
          </View>
          <View class="flex-1 p-2.5 rounded-[8px] bg-background border border-border flex-col gap-0.5">
            <Text class="text-[12px] text-muted-foreground">{t("stats.peakNps")}</Text>
            <Text class="text-[17px] font-semibold font-mono text-foreground">
              {st().peak_nps.toFixed(1)}
            </Text>
          </View>
          <View class="flex-1 p-2.5 rounded-[8px] bg-background border border-border flex-col gap-0.5">
            <Text class="text-[12px] text-muted-foreground">{t("stats.avgNps")}</Text>
            <Text class="text-[17px] font-semibold font-mono text-foreground">
              {st().avg_nps.toFixed(1)}
            </Text>
          </View>
        </View>

        <View class="flex-col gap-2">
          <SectionHeader title={t("stats.breakdown")} />
          <SurfaceCard class="gap-2">
            {rows().map((row) => {
              const pct = Math.min(100, Math.round((row.count / total()) * 100));
              return (
                <View class="flex-row items-center gap-2.5">
                  <Text class="w-12 text-[13px] font-medium text-muted-foreground">
                    {row.label}
                  </Text>
                  <View class="flex-1 h-1.5 rounded-[2px] bg-muted overflow-hidden">
                    <View
                      class="h-full rounded-[2px] bg-foreground/55"
                      style={{ width: `${pct}%` }}
                    />
                  </View>
                  <Text class="w-11 text-right text-[13px] font-mono font-medium text-foreground">
                    {String(row.count)}
                  </Text>
                </View>
              );
            })}
          </SurfaceCard>
        </View>

        <View class="flex-col gap-2">
          <SectionHeader title={t("stats.density")} />
          <DensityChart />
        </View>
      </View>
    </Scroll>
  );
}

function MuriTab() {
  const rep = () => muriReport();

  return (
    <Scroll class="flex-1 min-h-0 bg-card">
      <View class="p-3 flex-col gap-3">
        <View class="flex-row items-center justify-between gap-2">
          <View class="flex-row items-center gap-2">
            <View class="px-2.5 h-8 rounded-[6px] bg-background border border-border flex-row items-center gap-2">
              <Text class="text-[13px] text-muted-foreground">{t("muri.count")}</Text>
              <Text
                class={
                  rep().summary.muriCount > 0
                    ? "text-[14px] font-semibold font-mono text-destructive"
                    : "text-[14px] font-semibold font-mono text-foreground"
                }
              >
                {String(rep().summary.muriCount)}
              </Text>
            </View>
            <View class="px-2.5 h-8 rounded-[6px] bg-background border border-border flex-row items-center gap-2">
              <Text class="text-[13px] text-muted-foreground">{t("muri.warning")}</Text>
              <Text class="text-[14px] font-semibold font-mono text-foreground">
                {String(rep().summary.warningCount)}
              </Text>
            </View>
          </View>
          <ActionButton
            size="sm"
            variant="tonal"
            icon="refresh"
            label={t("muri.run")}
            onPress={() => { void runMuriCheck(); }}
          />
        </View>

        <If
          when={rep().items.length > 0}
          else={
            <SurfaceCard>
              <Text class="text-[13px] text-muted-foreground">{t("muri.clean")}</Text>
            </SurfaceCard>
          }
        >
          <View class="flex-col gap-1.5">
            <Each
              of={rep().items}
              key={(m, idx) => `${m.kind}-${m.line}-${m.timeSec}-${idx}`}
            >
              {(item) => (
                <Button
                  class="p-2.5 rounded-[8px] bg-background border border-border hover:bg-accent flex-col gap-1 transition-colors"
                  onPress={() => {
                    jumpToLineAndTime(
                      Math.max(0, item().line - 1),
                      Math.max(0, item().col - 1),
                      item().timeSec,
                    );
                  }}
                >
                  <View class="flex-row items-center justify-between w-full">
                    <Text
                      class={
                        item().level === "muri"
                          ? "text-[13px] font-semibold text-destructive"
                          : "text-[13px] font-semibold text-foreground"
                      }
                    >
                      {muriKindLabel(item().kind)}
                    </Text>
                    <Text class="text-[12px] font-mono text-muted-foreground">
                      {`${item().timeSec.toFixed(2)}s · L${item().line}`}
                    </Text>
                  </View>
                  <Text class="text-[13px] text-muted-foreground w-full">
                    {item().detail}
                  </Text>
                </Button>
              )}
            </Each>
          </View>
        </If>
      </View>
    </Scroll>
  );
}

export function RightPanel() {
  const cfg = () => settings();
  const muriCount = () => muriReport().summary.muriCount;

  // 严格锁定预览舞台为 1:1 正方形（预留 16px 呼吸边距，随容器缩放自动取 min(w, h) 并居中）
  const stageW = signal(580);
  const stageH = signal(580);
  const stageSide = computed(() =>
    Math.max(180, Math.floor(Math.min(stageW() - 16, stageH() - 16))),
  );

  return (
    <ResizablePanelGroup
      axis="vertical"
      class="flex-1 min-w-0 min-h-0 bg-card border-l border-r border-border"
      handleClass="bg-border group-hover:bg-foreground/35 transition-colors"
    >
      <ResizablePanel minSize={360}>
        <View class="flex-1 min-h-0 flex-col">
          {/* 严格 1:1 实时 GPU 谱面预览舞台 */}
          <View
            class="flex-1 min-h-0 bg-background items-center justify-center overflow-hidden p-2"
            onLayout={(ev) => {
              const w = ev?.bounds?.size?.width ?? 0;
              const h = ev?.bounds?.size?.height ?? 0;
              if (w > 24) stageW.set(w);
              if (h > 24) stageH.set(h);
            }}
          >
            <View
              class="bg-black border border-border overflow-hidden"
              style={{ width: stageSide(), height: stageSide() }}
            >
              <ChartPlayer class="flex-1" />
            </View>
          </View>

          {/* 紧凑克制的播放控制条 */}
          <View class="px-3 pt-1.5 pb-2.5 border-t border-border bg-card flex-col gap-2">
            {/* 第 1 行：全宽交互播放进度条 */}
            <PlayerScrubber />

            {/* 第 2 行：主播放控制 + 等宽时间码 */}
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-1">
                <ActionButton
                  variant="primary"
                  size="sm"
                  icon={isPlaying() ? "pause" : "play"}
                  label={isPlaying() ? t("player.pause") : t("player.play")}
                  onPress={() => { void togglePlay(); }}
                />
                <IconButton
                  size="sm"
                  icon="stop"
                  label={t("player.stop")}
                  onPress={() => { void stopPlay(); }}
                />
                <IconButton
                  size="sm"
                  icon="stepBack"
                  label={t("player.prevBeat")}
                  onPress={() => { void stepBeat(-1); }}
                />
                <IconButton
                  size="sm"
                  icon="stepForward"
                  label={t("player.nextBeat")}
                  onPress={() => { void stepBeat(1); }}
                />
              </View>

              <View class="flex-row items-center gap-1 shrink-0">
                <Text class="text-[13px] font-mono font-semibold text-foreground">
                  {formatTimecode(playheadSec())}
                </Text>
                <Text class="text-[12px] font-mono text-muted-foreground">
                  {`/ ${formatTimecode(durationSec())}`}
                </Text>
              </View>
            </View>

            {/* 第 3 行：多值循环选择 */}
            <View class="flex-row flex-wrap items-center gap-1.5">
              <CycleButton
                label={t("player.rate")}
                value={`${cfg().audio.playback_rate.toFixed(2)}x`}
                highlighted={Math.abs(cfg().audio.playback_rate - 1.0) > 0.01}
                onPress={() => {
                  const next = nextInList(RATES, cfg().audio.playback_rate);
                  void patchSettings((s) => {
                    s.audio.playback_rate = next;
                  });
                }}
              />
              <CycleButton
                label={t("player.speed")}
                value={cfg().player.note_speed.toFixed(1)}
                onPress={() => {
                  const next = nextInList(SPEEDS, cfg().player.note_speed);
                  void patchSettings((s) => {
                    s.player.note_speed = next;
                    s.player.touch_speed = next;
                  });
                }}
              />
              <CycleButton
                label={t("player.skin")}
                value={cfg().player.skin_preset.toUpperCase()}
                onPress={() => {
                  void patchSettings((s) => {
                    s.player.skin_preset = s.player.skin_preset === "Dx" ? "Sd" : "Dx";
                  });
                }}
              />
              <CycleButton
                label={t("player.center")}
                value={centerLabel(cfg().player.center_display)}
                highlighted={cfg().player.center_display !== "Off"}
                onPress={() => {
                  const next = nextInList(CENTERS, cfg().player.center_display);
                  void patchSettings((s) => {
                    s.player.center_display = next;
                  });
                }}
              />
            </View>

            {/* 第 4 行：布尔开关 */}
            <View class="flex-row flex-wrap items-center gap-1.5">
              <ToggleButton
                label={t("player.grid")}
                active={cfg().player.show_touch_grid}
                onPress={() => {
                  void patchSettings((s) => {
                    s.player.show_touch_grid = !s.player.show_touch_grid;
                  });
                }}
              />
              <ToggleButton
                label={t("player.muri")}
                active={cfg().player.show_muri_overlay}
                onPress={() => {
                  void patchSettings((s) => {
                    s.player.show_muri_overlay = !s.player.show_muri_overlay;
                  });
                }}
              />
              <ToggleButton
                label={t("player.inspector")}
                active={showInspector()}
                onPress={() => showInspector.set(!showInspector())}
              />
            </View>
          </View>
        </View>
      </ResizablePanel>

      <ResizablePanel size={260} minSize={170} maxSize={460} visible={showInspector()}>
        <View class="flex-1 min-h-0 flex-col border-t border-border bg-card">
          <TabBar
            tabs={[
              { value: "stats", label: t("inspector.stats") },
              {
                value: "muri",
                label: t("inspector.muri"),
                badge: muriCount() > 0 ? String(muriCount()) : undefined,
              },
            ]}
            value={inspectorTab()}
            onChange={(v) => inspectorTab.set(v)}
          />
          <If when={inspectorTab() === "stats"} else={<MuriTab />}>
            <StatsTab />
          </If>
        </View>
      </ResizablePanel>
    </ResizablePanelGroup>
  );
}
