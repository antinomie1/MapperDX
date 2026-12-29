import { Canvas, computed, Scroll, signal, Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import { t } from "../i18n";
import {
  activeDifficulty,
  addDifficulty,
  bgmPath,
  bookmarks,
  coverModalOpen,
  coverPath,
  deleteDifficulty,
  diagnostics,
  difficulties,
  encoderProbe,
  exportOpen,
  exportWavDialog,
  fileBaseName,
  insertInEditor,
  isWeb,
  jumpToLineAndTime,
  libraryDir,
  libraryItems,
  libraryQuery,
  maidataPath,
  metadata,
  openAudioDialog,
  openChartDialog,
  openChartPath,
  openCoverDialog,
  packZipDialog,
  pickLibraryDir,
  runMediaCompressPv,
  runMediaConvertAudio,
  runMediaPrependBlank,
  runTransform,
  saveChartDialog,
  scanLibrary,
  selectDifficulty,
  settings,
  showSidebar,
  sidebarSection,
  updateMetadata,
} from "../store";
import { canvasPalette } from "../theme";
import type { SidebarSection } from "../types";
import { Icon, type IconName } from "./Icons";
import {
  ActionButton,
  FieldRow,
  IconButton,
  PanelHeader,
  SectionHeader,
  SegmentedControl,
  SliderRow,
  SurfaceCard,
} from "./Primitives";

const NAV_ITEMS: { id: SidebarSection; icon: IconName; labelKey: string }[] = [
  { id: "project", icon: "folder", labelKey: "nav.project" },
  { id: "library", icon: "library", labelKey: "nav.library" },
  { id: "diagnostics", icon: "alert", labelKey: "nav.diagnostics" },
  { id: "tools", icon: "wrench", labelKey: "nav.tools" },
  { id: "media", icon: "film", labelKey: "nav.media" },
];

const SNIPPETS: { labelKey: string; code: string }[] = [
  { labelKey: "tools.snip.each", code: "{8}1/2,3/4,5/6,7/8," },
  { labelKey: "tools.snip.hold", code: "{4}1h[4:1],5h[4:1]," },
  { labelKey: "tools.snip.slide", code: "{4}1-5[8:3],5-1[8:3]," },
  { labelKey: "tools.snip.wifi", code: "{4}1w5[4:3],," },
  { labelKey: "tools.snip.touch", code: "{4}Cf,A1,B2,E3," },
  { labelKey: "tools.snip.break", code: "{4}1b,3b,5b,7b," },
];

// 33 区触控快捷面板传感器坐标（归一化半径 r ∈ [0, 1]）
interface SensorNode {
  id: string;
  x: number;
  y: number;
  r: number;
}

const TOUCH_SENSORS: SensorNode[] = (() => {
  const nodes: SensorNode[] = [{ id: "C", x: 0, y: 0, r: 0.17 }];
  for (let i = 1; i <= 8; i++) {
    const aDeg = -67.5 + (i - 1) * 45;
    const aRad = (aDeg * Math.PI) / 180;
    nodes.push({ id: `A${i}`, x: Math.cos(aRad) * 0.82, y: Math.sin(aRad) * 0.82, r: 0.12 });
    nodes.push({ id: `B${i}`, x: Math.cos(aRad) * 0.44, y: Math.sin(aRad) * 0.44, r: 0.11 });

    const dDeg = -90 + (i - 1) * 45;
    const dRad = (dDeg * Math.PI) / 180;
    nodes.push({ id: `D${i}`, x: Math.cos(dRad) * 0.82, y: Math.sin(dRad) * 0.82, r: 0.10 });
    nodes.push({ id: `E${i}`, x: Math.cos(dRad) * 0.56, y: Math.sin(dRad) * 0.56, r: 0.10 });
  }
  return nodes;
})();

export function ActivityBar() {
  const issueCount = () => diagnostics().length;

  return (
    <View class="w-12 py-2 flex-col items-center gap-1 border-r border-border bg-card">
      {NAV_ITEMS.map((item) => {
        const isActive = () => showSidebar() && sidebarSection() === item.id;
        const showBadge = () => item.id === "diagnostics" && issueCount() > 0;
        return (
          <Button
            class={
              isActive()
                ? "size-9 relative rounded-[6px] bg-accent border border-input items-center justify-center transition-colors"
                : "size-9 relative rounded-[6px] bg-transparent border border-transparent hover:bg-secondary items-center justify-center transition-colors"
            }
            selected={isActive()}
            accessibilityLabel={t(item.labelKey)}
            onPress={() => {
              if (showSidebar() && sidebarSection() === item.id) {
                showSidebar.set(false);
              } else {
                sidebarSection.set(item.id);
                showSidebar.set(true);
              }
            }}
          >
            <Icon
              name={item.icon}
              size={18}
              tone={isActive() ? "foreground" : "muted"}
            />
            <If when={showBadge()}>
              <View class="absolute -top-0.5 -right-0.5 min-w-4 h-4 px-1 rounded-[4px] bg-destructive items-center justify-center">
                <Text class="text-[10px] font-mono font-semibold text-destructive-foreground">
                  {String(issueCount() > 99 ? "99+" : issueCount())}
                </Text>
              </View>
            </If>
          </Button>
        );
      })}
    </View>
  );
}

/** 统一工程与谱面信息面板（整合文件资源、难度管理、元数据、书签与最近打开，不再割裂）。 */
function ProjectSection() {
  const chartName = () => fileBaseName(maidataPath()) ?? t("project.unsaved");
  const audioName = () => fileBaseName(bgmPath()) ?? t("project.none");
  const coverName = () => fileBaseName(coverPath()) ?? t("project.none");
  const recents = () => settings().recent_paths ?? [];

  const nextEmptySlot = () => {
    const empty = difficulties().find((d) => !d.hasChart);
    return empty ? empty.slot : null;
  };

  return (
    <View class="flex-col gap-4">
      {/* 资源与快捷操作 */}
      <View class="flex-col gap-2">
        <SectionHeader title={t("project.resources")} />
        <SurfaceCard class="gap-2">
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-row items-center gap-1.5">
              <Icon name="folder" size={14} tone="muted" />
              <Text class="text-[13px] text-muted-foreground">{t("project.chart")}</Text>
            </View>
            <Text class="text-[13px] font-mono text-foreground">{chartName()}</Text>
          </View>
          <View class="h-px bg-border/60" />
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-row items-center gap-1.5">
              <Icon name="music" size={14} tone="muted" />
              <Text class="text-[13px] text-muted-foreground">{t("project.audio")}</Text>
            </View>
            <Text class="text-[13px] font-mono text-foreground">{audioName()}</Text>
          </View>
          <View class="h-px bg-border/60" />
          <View class="flex-row items-center justify-between gap-2">
            <View class="flex-row items-center gap-1.5">
              <Icon name="image" size={14} tone="muted" />
              <Text class="text-[13px] text-muted-foreground">{t("project.cover")}</Text>
            </View>
            <Text class="text-[13px] font-mono text-foreground">{coverName()}</Text>
          </View>
        </SurfaceCard>

        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            icon="folder"
            label={t("project.openChart")}
            onPress={() => { void openChartDialog(); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            icon="music"
            label={t("project.loadAudio")}
            onPress={() => { void openAudioDialog(); }}
          />
        </View>
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            icon="image"
            label={t("project.loadCover")}
            onPress={() => { void openCoverDialog(); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            icon="zip"
            label={t("project.packZip")}
            onPress={() => { void packZipDialog(); }}
          />
        </View>
        <ActionButton
          variant="primary"
          size="sm"
          icon="save"
          label={t("project.save")}
          onPress={() => { void saveChartDialog(false); }}
        />
      </View>

      {/* 难度管理 */}
      <View class="flex-col gap-2">
        <SectionHeader
          title={t("project.difficulties")}
          trailing={
            <View class="flex-row items-center gap-1">
              <If when={nextEmptySlot() !== null}>
                <IconButton
                  size="sm"
                  icon="plus"
                  label={t("project.addDiff")}
                  onPress={() => {
                    const s = nextEmptySlot();
                    if (s !== null) void addDifficulty(s);
                  }}
                />
              </If>
              <IconButton
                size="sm"
                icon="trash"
                label={t("project.delDiff")}
                onPress={() => { void deleteDifficulty(activeDifficulty()); }}
              />
            </View>
          }
        />
        <View class="flex-col gap-1">
          <Each of={difficulties()} key={(d) => d.slot}>
            {(item) => {
              const active = () => activeDifficulty() === item().slot;
              return (
                <Button
                  class={
                    active()
                      ? "h-8 px-2.5 rounded-[6px] bg-accent border border-input flex-row items-center justify-between transition-colors"
                      : "h-8 px-2.5 rounded-[6px] bg-background/60 border border-transparent hover:bg-secondary flex-row items-center justify-between transition-colors"
                  }
                  selected={active()}
                  onPress={() => {
                    if (item().hasChart || active()) {
                      void selectDifficulty(item().slot);
                    } else {
                      void addDifficulty(item().slot);
                    }
                  }}
                >
                  <Text
                    class={
                      active()
                        ? "text-[13px] font-semibold text-foreground"
                        : item().hasChart
                          ? "text-[13px] font-medium text-foreground"
                          : "text-[13px] text-muted-foreground"
                    }
                  >
                    {item().label}
                  </Text>
                  <Text
                    class={
                      active()
                        ? "text-[12px] font-mono font-semibold text-foreground"
                        : "text-[12px] font-mono text-muted-foreground"
                    }
                  >
                    {item().level || (item().hasChart ? "—" : t("project.emptySlot"))}
                  </Text>
                </Button>
              );
            }}
          </Each>
        </View>
      </View>

      {/* 曲目与谱面元数据 */}
      <View class="flex-col gap-2">
        <SectionHeader title={t("project.metadata")} />
        <SurfaceCard class="gap-2.5">
          <FieldRow
            label={t("project.songTitle")}
            value={metadata().title}
            onChange={(v) => { void updateMetadata({ title: v }); }}
          />
          <FieldRow
            label={t("project.artist")}
            value={metadata().artist}
            onChange={(v) => { void updateMetadata({ artist: v }); }}
          />
          <View class="flex-row gap-2">
            <View class="flex-1">
              <FieldRow
                label={t("project.designer")}
                value={metadata().designer}
                onChange={(v) => { void updateMetadata({ designer: v }); }}
              />
            </View>
            <View class="flex-1">
              <FieldRow
                label={t("project.diffDesigner")}
                value={metadata().activeDesigner}
                onChange={(v) => { void updateMetadata({ activeDesigner: v }); }}
              />
            </View>
          </View>
          <View class="flex-row gap-2">
            <View class="flex-1">
              <FieldRow
                label={t("project.bpm")}
                value={metadata().wholeBpm}
                onChange={(v) => { void updateMetadata({ wholeBpm: v }); }}
              />
            </View>
            <View class="flex-1">
              <FieldRow
                label={t("project.offset")}
                value={metadata().firstOffsetSec}
                onChange={(v) => { void updateMetadata({ firstOffsetSec: v }); }}
              />
            </View>
          </View>
          <FieldRow
            label={t("project.level")}
            value={metadata().activeLevel}
            onChange={(v) => { void updateMetadata({ activeLevel: v }); }}
          />
        </SurfaceCard>
      </View>

      {/* 书签段落 */}
      <View class="flex-col gap-2">
        <SectionHeader
          title={t("project.bookmarks")}
          trailing={
            <ActionButton
              size="sm"
              variant="ghost"
              icon="bookmark"
              label={t("project.addBookmark")}
              onPress={() => insertInEditor("\n|| #Section\n")}
            />
          }
        />
        <If
          when={bookmarks().length > 0}
          else={
            <SurfaceCard>
              <Text class="text-[13px] text-muted-foreground">
                {t("project.noBookmarks")}
              </Text>
            </SurfaceCard>
          }
        >
          <View class="flex-col gap-1.5">
            <Each of={bookmarks()} key={(b, i) => `${b.line}-${b.title}-${i}`}>
              {(bm) => (
                <Button
                  class="h-8 px-2.5 rounded-[6px] bg-background border border-border hover:bg-accent flex-row items-center justify-between transition-colors"
                  onPress={() => {
                    jumpToLineAndTime(Math.max(0, bm().line - 1), 0, bm().timeSec);
                  }}
                >
                  <View class="flex-row items-center gap-2 min-w-0">
                    <Icon name="bookmark" size={14} tone="muted" />
                    <Text class="text-[13px] font-medium text-foreground">
                      {bm().title}
                    </Text>
                  </View>
                  <Text class="text-[12px] font-mono text-muted-foreground">
                    {`${bm().timeSec.toFixed(1)}s · L${bm().line}`}
                  </Text>
                </Button>
              )}
            </Each>
          </View>
        </If>
      </View>

      {/* 最近打开 */}
      <If when={recents().length > 0}>
        <View class="flex-col gap-2">
          <SectionHeader title={t("project.recent")} />
          <View class="flex-col gap-1">
            {recents().slice(0, 5).map((p) => (
              <Button
                class="h-8 px-2.5 rounded-[6px] bg-background/60 hover:bg-accent flex-row items-center gap-2 transition-colors"
                onPress={() => { void openChartPath(p); }}
              >
                <Icon name="folder" size={14} tone="muted" />
                <Text class="text-[13px] text-foreground flex-1">
                  {fileBaseName(p.replace(/[\\/]maidata\.txt$/i, "")) ?? fileBaseName(p)}
                </Text>
              </Button>
            ))}
          </View>
        </View>
      </If>
    </View>
  );
}

/** 谱库浏览器（极速扫描目录并一键切换曲目）。 */
function LibrarySection() {
  const filtered = computed(() => {
    const q = libraryQuery().trim().toLowerCase();
    const list = libraryItems();
    if (!q) return list;
    return list.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.artist.toLowerCase().includes(q) ||
        item.folder.toLowerCase().includes(q) ||
        item.levels.some((lv) => lv.toLowerCase().includes(q)),
    );
  });

  return (
    <View class="flex-col gap-3">
      <View class="flex-row items-center gap-2">
        <ActionButton
          class="flex-1"
          size="sm"
          variant="tonal"
          icon="folder"
          label={t("library.pickDir")}
          onPress={() => { void pickLibraryDir(); }}
        />
        <IconButton
          size="sm"
          icon="refresh"
          label={t("library.refresh")}
          onPress={() => { void scanLibrary(); }}
        />
      </View>

      <If when={Boolean(libraryDir())}>
        <Text class="text-[12px] font-mono text-muted-foreground">
          {`${fileBaseName(libraryDir())} · ${t("library.count", { count: libraryItems().length })}`}
        </Text>
        <Input
          class="h-9 px-2.5 rounded-[6px] bg-background border border-input text-[13px] text-foreground focus:border-ring"
          value={libraryQuery()}
          placeholder={t("library.searchPlaceholder")}
          onChange={(v: unknown) =>
            libraryQuery.set(
              typeof v === "string" ? v : ((v as { value?: string } | null)?.value ?? ""),
            )
          }
        />
      </If>

      <If
        when={filtered().length > 0}
        else={
          <SurfaceCard>
            <Text class="text-[13px] text-muted-foreground">
              {libraryDir() ? t("library.noMatch") : t("library.empty")}
            </Text>
          </SurfaceCard>
        }
      >
        <View class="flex-col gap-2">
          <Each of={filtered()} key={(item) => item.path}>
            {(item) => {
              const isCurrent = () => maidataPath() === item().path;
              return (
                <Button
                  class={
                    isCurrent()
                      ? "p-2.5 rounded-[8px] bg-accent border border-input flex-col gap-1 transition-colors"
                      : "p-2.5 rounded-[8px] bg-background border border-border hover:bg-secondary flex-col gap-1 transition-colors"
                  }
                  onPress={() => { void openChartPath(item().path); }}
                >
                  <View class="flex-row items-center justify-between gap-2 w-full">
                    <Text class="text-[13px] font-semibold text-foreground flex-1">
                      {item().title}
                    </Text>
                    <If when={item().levels.length > 0}>
                      <View class="px-1.5 h-5 rounded-[4px] bg-secondary border border-border items-center justify-center">
                        <Text class="text-[11px] font-mono font-medium text-foreground">
                          {item().levels[item().levels.length - 1]}
                        </Text>
                      </View>
                    </If>
                  </View>
                  <View class="flex-row items-center justify-between w-full">
                    <Text class="text-[12px] text-muted-foreground">
                      {item().artist || item().folder}
                    </Text>
                    <View class="flex-row items-center gap-1.5">
                      <If when={item().hasAudio}>
                        <Icon name="music" size={12} tone="foreground" />
                      </If>
                      <If when={item().hasCover}>
                        <Icon name="image" size={12} tone="muted" />
                      </If>
                    </View>
                  </View>
                </Button>
              );
            }}
          </Each>
        </View>
      </If>
    </View>
  );
}

/** 统一语法与无理诊断列表（点击同步定位编辑器行号与播放器时间）。 */
function DiagnosticsSection() {
  const filter = signal<"all" | "simai" | "muri">("all");
  const filtered = computed(() => {
    const f = filter();
    const list = diagnostics();
    if (f === "all") return list;
    return list.filter((d) => d.source === f);
  });

  return (
    <View class="flex-col gap-3">
      <SegmentedControl<"all" | "simai" | "muri">
        value={filter()}
        options={[
          { value: "all", label: t("diag.filterAll") },
          { value: "simai", label: t("diag.filterSyntax") },
          { value: "muri", label: t("diag.filterMuri") },
        ]}
        onChange={(v) => filter.set(v)}
      />

      <If
        when={filtered().length > 0}
        else={
          <SurfaceCard>
            <Text class="text-[13px] text-muted-foreground">{t("diag.clean")}</Text>
          </SurfaceCard>
        }
      >
        <View class="flex-col gap-1.5">
          <Each
            of={filtered()}
            key={(d, i) => `${d.source}-${d.line}-${d.col}-${i}`}
          >
            {(item) => (
              <Button
                class="p-2.5 rounded-[8px] bg-background border border-border hover:bg-accent flex-col gap-1 transition-colors"
                onPress={() => {
                  jumpToLineAndTime(item().line, item().col, item().timeSec);
                }}
              >
                <View class="flex-row items-center justify-between w-full">
                  <Text
                    class={
                      item().severity === "error"
                        ? "text-[13px] font-semibold text-destructive"
                        : "text-[13px] font-semibold text-foreground"
                    }
                  >
                    {item().source === "muri" ? t("diag.muri") : t("diag.syntax")}
                  </Text>
                  <Text class="text-[12px] font-mono text-muted-foreground">
                    {`L${item().line + 1}:C${item().col + 1}`}
                  </Text>
                </View>
                <Text class="text-[13px] text-muted-foreground w-full">
                  {item().message}
                </Text>
              </Button>
            )}
          </Each>
        </View>
      </If>
    </View>
  );
}

/** 33 区触控快捷编写圆盘（点击任意 A/B/C/D/E 传感器直接插入到光标处）。 */
function TouchQuickPad() {
  const mode = signal<"tap" | "hanabi" | "hold">("tap");
  const hovered = signal<string | null>(null);
  const padSize = signal(220);

  const hitSensor = (lx: number, ly: number): string | null => {
    const s = Math.max(40, padSize());
    const cx = s * 0.5;
    const cy = s * 0.5;
    const rad = s * 0.44;
    const nx = (lx - cx) / rad;
    const ny = (ly - cy) / rad;
    let best: string | null = null;
    let bestDist = 0.22;
    for (const node of TOUCH_SENSORS) {
      const d = Math.hypot(nx - node.x, ny - node.y);
      if (d <= node.r * 1.15 && d < bestDist) {
        bestDist = d;
        best = node.id;
      }
    }
    return best;
  };

  return (
    <SurfaceCard class="items-center gap-2.5">
      <View class="w-full">
        <SegmentedControl<"tap" | "hanabi" | "hold">
          value={mode()}
          options={[
            { value: "tap", label: t("tools.touchMode.tap") },
            { value: "hanabi", label: t("tools.touchMode.hanabi") },
            { value: "hold", label: t("tools.touchMode.hold") },
          ]}
          onChange={(v) => mode.set(v)}
        />
      </View>

      <View
        class="size-[216px] relative"
        onLayout={(ev) => {
          const w = ev?.bounds?.size?.width ?? 216;
          if (w > 40) padSize.set(w);
        }}
        onMouseMove={(ev) => {
          const x = ev?.position?.x;
          const y = ev?.position?.y;
          if (typeof x === "number" && typeof y === "number") {
            hovered.set(hitSensor(x, y));
          }
        }}
        onMouseLeave={() => hovered.set(null)}
        onPressDown={(ev) => {
          const x = ev?.position?.x ?? 0;
          const y = ev?.position?.y ?? 0;
          const hit = hitSensor(x, y);
          if (!hit) return;
          const m = mode();
          const suffix = m === "hanabi" ? "f" : m === "hold" ? "h[4:1]" : "";
          insertInEditor(`${hit}${suffix},`);
        }}
      >
        <Canvas
          class="absolute inset-0 pointer-events-none"
          draw={(cx, sz) => {
            const s = Math.min(sz.width, sz.height);
            if (s < 20) return;
            const pal = canvasPalette(settings().theme_id);
            const mid = s * 0.5;
            const rad = s * 0.44;
            const hov = hovered();

            // 外盘背景环
            cx.fillStyle = pal.surface;
            cx.strokeStyle = pal.border;
            cx.lineWidth = 1.5;
            cx.beginPath();
            cx.arc(mid, mid, rad * 1.04, 0, Math.PI * 2);
            cx.fill();
            cx.stroke();

            for (const node of TOUCH_SENSORS) {
              const x = mid + node.x * rad;
              const y = mid + node.y * rad;
              const r = node.r * rad;
              const isHov = hov === node.id;
              cx.fillStyle = isHov
                ? pal.accent
                : node.id === "C"
                  ? pal.accentSoft
                  : pal.surfaceElevated;
              cx.strokeStyle = isHov ? pal.accent : pal.border;
              cx.lineWidth = 1;
              cx.beginPath();
              cx.arc(x, y, r, 0, Math.PI * 2);
              cx.fill();
              cx.stroke();

              cx.fillStyle = isHov ? pal.bg : pal.text;
              cx.font = node.id === "C" ? "11px monospace" : "9px monospace";
              const ox = node.id.length === 1 ? -3.5 : -6;
              cx.fillText(node.id, x + ox, y + 3.5);
            }
          }}
        />
      </View>
    </SurfaceCard>
  );
}

/** BPM 节拍连点测速器。 */
function BpmTapperCard() {
  const taps = signal<number[]>([]);
  const detectedBpm = computed(() => {
    const arr = taps();
    if (arr.length < 2) return null;
    const span = arr[arr.length - 1] - arr[0];
    if (span <= 50) return null;
    return Number((((arr.length - 1) * 60000) / span).toFixed(1));
  });

  return (
    <SurfaceCard class="gap-2.5">
      <View class="flex-row items-center justify-between">
        <Text class="text-[19px] font-semibold font-mono text-foreground">
          {detectedBpm() !== null ? `${detectedBpm()!.toFixed(1)} BPM` : "— BPM"}
        </Text>
        <View class="flex-row items-center gap-1.5">
          <ActionButton
            size="sm"
            variant="ghost"
            label={t("tools.tapReset")}
            onPress={() => taps.set([])}
          />
          <ActionButton
            size="sm"
            variant="tonal"
            disabled={detectedBpm() === null}
            label={t("tools.tapApply")}
            onPress={() => {
              const b = detectedBpm();
              if (b !== null) void updateMetadata({ wholeBpm: String(b) });
            }}
          />
        </View>
      </View>
      <ActionButton
        variant="primary"
        icon="metronome"
        label={t("tools.tapBtn")}
        onPress={() => {
          const now = Date.now();
          taps.update((prev) => {
            if (prev.length > 0 && now - prev[prev.length - 1] > 2500) {
              return [now];
            }
            const next = [...prev, now];
            return next.length > 12 ? next.slice(next.length - 12) : next;
          });
        }}
      />
      <Text class="text-[12px] text-muted-foreground">{t("tools.tapHint")}</Text>
    </SurfaceCard>
  );
}

/** 制谱工具面板（盘面变换 + 33 区触控面板 + BPM 测速 + 常用片段）。 */
function ToolsSection() {
  return (
    <View class="flex-col gap-4">
      <View class="flex-col gap-2">
        <SectionHeader title={t("tools.transform")} />
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.mirrorH")}
            onPress={() => { void runTransform("mirror", { axis: "h" }); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.mirrorV")}
            onPress={() => { void runTransform("mirror", { axis: "v" }); }}
          />
        </View>
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.mirrorBoth")}
            onPress={() => { void runTransform("mirror", { axis: "both" }); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.resetLane1")}
            onPress={() => { void runTransform("resetLane1"); }}
          />
        </View>
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.rotateCw")}
            onPress={() => { void runTransform("rotate", { steps: 1 }); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.rotateCcw")}
            onPress={() => { void runTransform("rotate", { steps: -1 }); }}
          />
        </View>
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            variant="tonal"
            label={t("tools.format")}
            onPress={() => { void runTransform("format"); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.fullwidth")}
            onPress={() => { void runTransform("fullwidth"); }}
          />
        </View>
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.autoDuration")}
            onPress={() => { void runTransform("autoDuration"); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            label={t("tools.stripAlpha")}
            onPress={() => { void runTransform("stripAlpha"); }}
          />
        </View>
      </View>

      <View class="flex-col gap-2">
        <SectionHeader title={t("tools.touchPad")} />
        <TouchQuickPad />
      </View>

      <View class="flex-col gap-2">
        <SectionHeader title={t("tools.bpmTapper")} />
        <BpmTapperCard />
      </View>

      <View class="flex-col gap-2">
        <SectionHeader title={t("tools.snippets")} />
        <View class="flex-col gap-1.5">
          {SNIPPETS.map((s) => (
            <Button
              class="h-8 px-2.5 rounded-[6px] bg-background border border-border hover:bg-accent flex-row items-center justify-between transition-colors"
              onPress={() => insertInEditor(s.code)}
            >
              <Text class="text-[13px] font-medium text-foreground">{t(s.labelKey)}</Text>
              <Text class="text-[12px] font-mono text-muted-foreground">{s.code}</Text>
            </Button>
          ))}
        </View>
      </View>
    </View>
  );
}

/** 导出与音视频工具面板。 */
function MediaSection() {
  const padSec = signal(2.0);
  const ffmpegCliOk = () => !isWeb && Boolean(encoderProbe().binary_available ?? encoderProbe().ffmpeg_available);

  return (
    <View class="flex-col gap-4">
      <View class="flex-col gap-2">
        <SectionHeader title={t("media.exportGroup")} />
        <ActionButton
          variant="primary"
          icon="export"
          label={t("media.exportVideo")}
          onPress={() => exportOpen.set(true)}
        />
        <ActionButton
          variant="tonal"
          icon="image"
          label={t("media.exportCover")}
          onPress={() => coverModalOpen.set(true)}
        />
        <View class="flex-row gap-2">
          <ActionButton
            class="flex-1"
            size="sm"
            icon="music"
            label={t("media.exportWav")}
            onPress={() => { void exportWavDialog(); }}
          />
          <ActionButton
            class="flex-1"
            size="sm"
            icon="zip"
            label={t("media.packZip")}
            onPress={() => { void packZipDialog(); }}
          />
        </View>
      </View>

      <If when={!isWeb}>
        <View class="flex-col gap-2">
          <SectionHeader title={t("media.audioTools")} />
          <SurfaceCard class="gap-3">
            <SliderRow
              label={t("media.prependSec")}
              valueText={`${padSec().toFixed(1)}s`}
              value={padSec()}
              min={0.5}
              max={10}
              step={0.5}
              onChange={(v) => padSec.set(v)}
            />
            <ActionButton
              size="sm"
              variant="tonal"
              disabled={!ffmpegCliOk() || !bgmPath()}
              label={t("media.prependBtn")}
              onPress={() => { void runMediaPrependBlank(padSec(), true); }}
            />
            <View class="flex-row gap-1.5">
              <ActionButton
                class="flex-1"
                size="sm"
                disabled={!ffmpegCliOk() || !bgmPath()}
                label={t("media.convertMp3")}
                onPress={() => { void runMediaConvertAudio("mp3"); }}
              />
              <ActionButton
                class="flex-1"
                size="sm"
                disabled={!ffmpegCliOk() || !bgmPath()}
                label={t("media.convertOgg")}
                onPress={() => { void runMediaConvertAudio("ogg"); }}
              />
              <ActionButton
                class="flex-1"
                size="sm"
                disabled={!ffmpegCliOk() || !bgmPath()}
                label={t("media.convertWav")}
                onPress={() => { void runMediaConvertAudio("wav"); }}
              />
            </View>
          </SurfaceCard>
        </View>

        <View class="flex-col gap-2">
          <SectionHeader title={t("media.videoTools")} />
          <SurfaceCard class="gap-2">
            <ActionButton
              size="sm"
              icon="film"
              disabled={!ffmpegCliOk()}
              label={t("media.compressPv")}
              onPress={() => { void runMediaCompressPv(); }}
            />
            <If when={!ffmpegCliOk()}>
              <Text class="text-[12px] text-muted-foreground">{t("media.ffmpegHint")}</Text>
            </If>
          </SurfaceCard>
        </View>
      </If>
    </View>
  );
}

export function SidebarPanel() {
  const title = () => {
    const sec = sidebarSection();
    if (sec === "library") return t("library.title");
    if (sec === "diagnostics") return t("diag.title");
    if (sec === "tools") return t("tools.title");
    if (sec === "media") return t("media.title");
    return t("project.title");
  };

  return (
    <View class="flex-1 min-h-0 flex-col bg-card border-r border-border">
      <PanelHeader title={title()} />
      <Scroll class="flex-1 min-h-0">
        <View class="p-3">
          <If when={sidebarSection() === "project"}>
            <ProjectSection />
          </If>
          <If when={sidebarSection() === "library"}>
            <LibrarySection />
          </If>
          <If when={sidebarSection() === "diagnostics"}>
            <DiagnosticsSection />
          </If>
          <If when={sidebarSection() === "tools"}>
            <ToolsSection />
          </If>
          <If when={sidebarSection() === "media"}>
            <MediaSection />
          </If>
        </View>
      </Scroll>
    </View>
  );
}
