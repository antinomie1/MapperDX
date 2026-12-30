import { effect, Text, View } from "nsh";
import { MenuBar } from "nsh/base";
import { Menu } from "nsh/desktop";
import { t } from "../i18n";
import {
  activeDifficulty,
  coverModalOpen,
  difficulties,
  dirty,
  exportOpen,
  exportPlainDialog,
  exportWavDialog,
  findOpen,
  isWeb,
  metadata,
  newProject,
  openAudioDialog,
  openChartDialog,
  openCoverDialog,
  openExternalUrl,
  openFolderDialog,
  packZipDialog,
  patchSettings,
  runMuriCheck,
  runTransform,
  saveChartDialog,
  settings,
  settingsOpen,
  showBottom,
  showInspector,
  showSidebar,
  stopPlay,
  toggleAlphaSyntax,
  toggleLayoutSwap,
  togglePlay,
} from "../store";
import { ActionButton, IconButton } from "./Primitives";

export function useApplicationMenu(): void {
  effect(() => {
    if (isWeb) return;
    const cfg = settings();
    const alpha = cfg.enable_alpha_syntax;
    const theme = cfg.theme_id;
    const sidebarOn = showSidebar();
    const bottomOn = showBottom();
    const inspectorOn = showInspector();

    Menu.setApplicationMenu([
      {
        label: t("menu.file"),
        submenu: [
          { label: t("menu.file.new"), shortcut: "mod+n", onSelect: () => { void newProject(); } },
          { label: t("menu.file.open"), shortcut: "mod+o", onSelect: () => { void openChartDialog(); } },
          { label: t("menu.file.openAudio"), onSelect: () => { void openAudioDialog(); } },
          { label: t("menu.file.openCover"), onSelect: () => { void openCoverDialog(); } },
          { type: "separator" },
          { label: t("menu.file.save"), shortcut: "mod+s", onSelect: () => { void saveChartDialog(false); } },
          { label: t("menu.file.saveAs"), shortcut: "mod+shift+s", onSelect: () => { void saveChartDialog(true); } },
          { label: t("menu.file.packZip"), onSelect: () => { void packZipDialog(); } },
          { type: "separator" },
          { label: t("menu.file.exportPlain"), onSelect: () => { void exportPlainDialog(); } },
          ...(isWeb
            ? []
            : [
                { label: t("menu.file.exportWav"), onSelect: () => { void exportWavDialog(); } },
              ]),
          { label: t("menu.file.exportCover"), onSelect: () => coverModalOpen.set(true) },
          ...(isWeb
            ? []
            : [
                { label: t("menu.file.exportVideo"), shortcut: "mod+e", onSelect: () => exportOpen.set(true) },
              ]),
          { type: "separator" },
          { label: t("menu.file.settings"), shortcut: "mod+,", onSelect: () => settingsOpen.set(true) },
        ],
      },
      {
        label: t("menu.edit"),
        submenu: [
          { role: "undo" },
          { role: "redo" },
          { type: "separator" },
          { role: "cut" },
          { role: "copy" },
          { role: "paste" },
          { role: "selectAll" },
          { label: t("menu.edit.find"), shortcut: "mod+f", onSelect: () => findOpen.set(!findOpen()) },
          { type: "separator" },
          { label: t("menu.edit.format"), onSelect: () => { void runTransform("format"); } },
          { label: t("menu.edit.fullwidth"), onSelect: () => { void runTransform("fullwidth"); } },
          { label: t("menu.edit.autoDuration"), onSelect: () => { void runTransform("autoDuration"); } },
          { label: t("menu.edit.resetLane1"), onSelect: () => { void runTransform("resetLane1"); } },
          { type: "separator" },
          { label: t("menu.edit.mirrorH"), onSelect: () => { void runTransform("mirror", { axis: "h" }); } },
          { label: t("menu.edit.mirrorV"), onSelect: () => { void runTransform("mirror", { axis: "v" }); } },
          { label: t("menu.edit.rotateCw"), onSelect: () => { void runTransform("rotate", { steps: 1 }); } },
          { label: t("menu.edit.rotateCcw"), onSelect: () => { void runTransform("rotate", { steps: -1 }); } },
          { label: t("menu.edit.stripAlpha"), onSelect: () => { void runTransform("stripAlpha"); } },
        ],
      },
      {
        label: t("menu.chart"),
        submenu: [
          { label: t("menu.chart.playPause"), shortcut: "f5", onSelect: () => { void togglePlay(); } },
          { label: t("menu.chart.stop"), shortcut: "shift+f5", onSelect: () => { void stopPlay(); } },
          { type: "separator" },
          {
            label: t("menu.chart.runMuri"),
            shortcut: "f6",
            onSelect: () => { void runMuriCheck(); },
          },
          {
            label: t("menu.chart.alpha"),
            checked: alpha,
            onSelect: () => { void toggleAlphaSyntax(); },
          },
        ],
      },
      {
        label: t("menu.view"),
        submenu: [
          {
            label: t("menu.view.swapLayout"),
            checked: cfg.swap_layout,
            onSelect: () => { void toggleLayoutSwap(); },
          },
          { type: "separator" },
          {
            label: t("menu.view.sidebar"),
            shortcut: "mod+b",
            checked: sidebarOn,
            onSelect: () => showSidebar.set(!showSidebar()),
          },
          {
            label: t("menu.view.bottomDock"),
            shortcut: "mod+j",
            checked: bottomOn,
            onSelect: () => showBottom.set(!showBottom()),
          },
          {
            label: t("menu.view.inspector"),
            checked: inspectorOn,
            onSelect: () => showInspector.set(!showInspector()),
          },
          { type: "separator" },
          {
            label: t("menu.view.touchGrid"),
            checked: cfg.player.show_touch_grid,
            onSelect: () => {
              void patchSettings((s) => {
                s.player.show_touch_grid = !s.player.show_touch_grid;
              });
            },
          },
          {
            label: t("menu.view.muriOverlay"),
            checked: cfg.player.show_muri_overlay,
            onSelect: () => {
              void patchSettings((s) => {
                s.player.show_muri_overlay = !s.player.show_muri_overlay;
              });
            },
          },
          { type: "separator" },
          {
            label: t("menu.view.themeDark"),
            checked: theme === "dark",
            onSelect: () => {
              void patchSettings((s) => {
                s.theme_id = "dark";
              });
            },
          },
          {
            label: t("menu.view.themeLight"),
            checked: theme === "light",
            onSelect: () => {
              void patchSettings((s) => {
                s.theme_id = "light";
              });
            },
          },
        ],
      },
    ]);
  });
}

export function TopBar() {
  const currentDiff = () => {
    const slot = activeDifficulty();
    return difficulties().find((d) => d.slot === slot) ?? null;
  };

  const diffLabel = () => {
    const found = currentDiff();
    if (!found) return "";
    return found.level ? `${found.label} ${found.level}` : found.label;
  };

  const titleText = () => metadata().title.trim() || t("top.untitled");
  const isDark = () => settings().theme_id !== "light";

  return (
    <View class="h-11 px-3 flex-row items-center justify-between border-b border-border bg-card">
      {/* 左侧主菜单栏（桌面端原生菜单；Web 端精简工具栏） */}
      <View class="flex-row items-center gap-1 min-w-0">
        <If
          when={!isWeb}
          else={
            <>
              <ActionButton
                size="sm"
                variant="ghost"
                icon="folder"
                label={t("project.openFolder")}
                onPress={() => { void openFolderDialog(); }}
              />
              <ActionButton
                size="sm"
                variant="ghost"
                icon="save"
                label={t("project.save")}
                onPress={() => { void saveChartDialog(false); }}
              />
              <ActionButton
                size="sm"
                variant="ghost"
                icon="zip"
                label={t("project.packZip")}
                onPress={() => { void packZipDialog(); }}
              />
            </>
          }
        >
          <MenuBar
            titleClass="h-8 px-2.5 rounded-[6px] text-[14px] font-medium text-foreground hover:bg-accent aria-expanded:bg-accent transition-colors flex-row items-center justify-center"
            popupClass="min-w-52 py-1.5 rounded-[8px] bg-popover border border-border"
            itemClass="h-8 px-2.5 mx-1.5 rounded-[6px] text-[13px] text-foreground hover:bg-accent focus:bg-accent disabled:opacity-40 flex-row items-center justify-start text-left"
            shortcutClass="text-[12px] font-mono text-muted-foreground pl-5"
            checkClass="w-4 text-[13px]"
            separatorClass="my-1.5 h-px bg-border"
          />
        </If>
      </View>

      {/* 中间曲目与难度标识（无胶囊滥用、无彩色圆点） */}
      <View class="h-8 px-3 rounded-[6px] bg-background border border-border flex-row items-center justify-center gap-2">
        <Text class="text-[13px] font-semibold text-foreground">
          {dirty() ? `${titleText()} *` : titleText()}
        </Text>
        <If when={Boolean(diffLabel())}>
          <View class="h-3.5 w-px bg-border" />
          <Text class="text-[12px] font-mono font-medium text-muted-foreground">
            {diffLabel()}
          </Text>
        </If>
      </View>

      {/* 右侧统一图标工具栏 */}
      <View class="flex-row items-center gap-1">
        <IconButton
          size="sm"
          icon="swap"
          label={t("top.swapLayout")}
          active={settings().swap_layout}
          onPress={() => { void toggleLayoutSwap(); }}
        />
        <IconButton
          size="sm"
          icon="sidebar"
          label={t("top.toggleSidebar")}
          active={showSidebar()}
          onPress={() => showSidebar.set(!showSidebar())}
        />
        <IconButton
          size="sm"
          icon="dockBottom"
          label={t("top.toggleBottom")}
          active={showBottom()}
          onPress={() => showBottom.set(!showBottom())}
        />
        <IconButton
          size="sm"
          icon="inspector"
          label={t("top.toggleInspector")}
          active={showInspector()}
          onPress={() => showInspector.set(!showInspector())}
        />

        <View class="h-5 w-px bg-border mx-1" />

        <IconButton
          size="sm"
          icon="github"
          label={t("top.github")}
          onPress={() => {
            void openExternalUrl("https://github.com/antinomie1/MapperDX");
          }}
        />
        <IconButton
          size="sm"
          icon={isDark() ? "sun" : "moon"}
          label={t("top.themeToggle")}
          onPress={() => {
            void patchSettings((s) => {
              s.theme_id = isDark() ? "light" : "dark";
            });
          }}
        />
        <If when={!isWeb}>
          <IconButton
            size="sm"
            icon="export"
            label={t("top.export")}
            active={exportOpen()}
            onPress={() => exportOpen.set(true)}
          />
        </If>
        <IconButton
          size="sm"
          icon="gear"
          label={t("top.settings")}
          active={settingsOpen()}
          onPress={() => settingsOpen.set(true)}
        />
      </View>
    </View>
  );
}
