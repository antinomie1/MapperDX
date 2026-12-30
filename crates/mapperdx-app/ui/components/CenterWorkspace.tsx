import { cleanup, computed, effect, Scroll, signal, Text, View } from "nsh";
import { Editor, Input, ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { t } from "../i18n";
import {
  activeDifficulty,
  activeFollowRange,
  bottomTab,
  chartText,
  cursorTimeSec,
  diagnostics,
  difficulties,
  findOpen,
  isPlaying,
  jumpEditorToTime,
  logs,
  loopRange,
  playheadSec,
  registerEditorBridge,
  runTransform,
  seekTo,
  selectDifficulty,
  setLoop,
  settings,
  showBottom,
  timelineZoom,
  updateChartText,
  updateCursor,
  updateSelectionSummary,
} from "../store";
import { ActionButton, IconButton, TabBar } from "./Primitives";
import { TimelineCanvas } from "./TimelineCanvas";

interface EditorApiLike {
  focus: () => void;
  insert: (text: string) => void;
  setSelections: (
    sels: { anchor: { line: number; column: number }; head: { line: number; column: number } }[],
  ) => void;
  scrollToLine: (line: number) => void;
  selectedText: () => string;
  replace: (text: string) => void;
  replaceAll: (text: string) => { count: number };
}

export function CenterWorkspace() {
  let editorApi: EditorApiLike | null = null;
  const searchQuery = signal("");
  const replaceQuery = signal("");

  const bindRef = (api: unknown) => {
    editorApi = (api as EditorApiLike | null) ?? null;
    if (editorApi) {
      registerEditorBridge({
        revealLine: (line0: number, col0 = 0) => {
          const pos = { line: line0, column: col0 };
          editorApi?.setSelections([{ anchor: pos, head: pos }]);
          editorApi?.scrollToLine(line0);
          editorApi?.focus();
        },
        insertAtCursor: (text: string) => {
          editorApi?.insert(text);
          editorApi?.focus();
        },
        getSelectedText: () => editorApi?.selectedText() ?? "",
        replaceSelection: (text: string) => {
          editorApi?.insert(text);
        },
      });
    } else {
      registerEditorBridge(null);
    }
  };

  cleanup(() => registerEditorBridge(null));

  const editorDiags = computed(() =>
    diagnostics().map((d) => ({
      range: {
        start: { line: d.line, column: d.col },
        end: { line: d.line, column: d.col + d.len },
      },
      severity: d.severity,
      message: d.message,
      source: d.source,
    })),
  );

  const editorDecorations = computed(() => {
    const r = activeFollowRange();
    if (!r) return [];
    return [
      {
        range: {
          start: { line: r.startLine, column: r.startCol },
          end: { line: r.endLine, column: r.endCol },
        },
        class: "bg-foreground/15 text-foreground rounded-[2px]",
        lineClass: "bg-foreground/[0.06]",
      },
    ];
  });

  // 播放期间自动滚动到当前高亮音符所在行（不抢光标与焦点）
  let lastFollowedLine = -1;
  effect(() => {
    const playing = isPlaying();
    const r = activeFollowRange();
    if (!r) {
      lastFollowedLine = -1;
      return;
    }
    if (playing && r.startLine !== lastFollowedLine) {
      lastFollowedLine = r.startLine;
      editorApi?.scrollToLine(r.startLine);
    } else if (!playing) {
      lastFollowedLine = -1;
    }
  });

  // 多难度快速标签页：显示所有已有谱面（及当前激活槽位）
  const diffTabs = computed(() => {
    const cur = activeDifficulty();
    const list = difficulties().filter((d) => d.hasChart || d.slot === cur);
    if (list.length === 0) {
      return [{ value: String(cur), label: t("editor.title") }];
    }
    return list.map((d) => ({
      value: String(d.slot),
      label: d.level ? `${d.label} ${d.level}` : d.label,
      badge: d.slot === cur && diagnostics().length > 0 ? String(diagnostics().length) : undefined,
    }));
  });

  const searchProp = computed(() => {
    const q = searchQuery();
    return findOpen() && q.length > 0 ? { query: q } : undefined;
  });

  return (
    <ResizablePanelGroup
      axis="vertical"
      class="flex-1 min-w-0 min-h-0 bg-background"
      handleClass="bg-border group-hover:bg-foreground/35 transition-colors"
    >
      <ResizablePanel minSize={240}>
        <View class="flex-1 min-h-0 flex-col bg-background">
          <TabBar
            tabs={diffTabs()}
            value={String(activeDifficulty())}
            onChange={(slotStr) => {
              const slot = Number(slotStr);
              if (slot !== activeDifficulty()) void selectDifficulty(slot);
            }}
            trailing={
              <>
                <IconButton
                  size="sm"
                  icon="search"
                  label={t("editor.find")}
                  active={findOpen()}
                  onPress={() => findOpen.set(!findOpen())}
                />
                <IconButton
                  size="sm"
                  icon="locate"
                  label={t("editor.jumpCursor")}
                  onPress={() => { void seekTo(cursorTimeSec()); }}
                />
                <ActionButton
                  size="sm"
                  variant="tonal"
                  label={t("editor.normalize")}
                  onPress={() => { void runTransform("format"); }}
                />
              </>
            }
          />

          {/* 可折叠查找与替换栏 */}
          <If when={findOpen()}>
            <View class="px-3 py-2 border-b border-border bg-card flex-row items-center gap-2">
              <Input
                class="flex-1 h-8 px-2.5 rounded-[6px] bg-background border border-input text-[13px] text-foreground focus:border-ring"
                value={searchQuery()}
                placeholder={t("editor.findPlaceholder")}
                onChange={(v: unknown) =>
                  searchQuery.set(
                    typeof v === "string" ? v : ((v as { value?: string } | null)?.value ?? ""),
                  )
                }
              />
              <Input
                class="flex-1 h-8 px-2.5 rounded-[6px] bg-background border border-input text-[13px] text-foreground focus:border-ring"
                value={replaceQuery()}
                placeholder={t("editor.replacePlaceholder")}
                onChange={(v: unknown) =>
                  replaceQuery.set(
                    typeof v === "string" ? v : ((v as { value?: string } | null)?.value ?? ""),
                  )
                }
              />
              <ActionButton
                size="sm"
                label={t("editor.replace")}
                onPress={() => editorApi?.replace(replaceQuery())}
              />
              <ActionButton
                size="sm"
                variant="tonal"
                label={t("editor.replaceAll")}
                onPress={() => { editorApi?.replaceAll(replaceQuery()); }}
              />
              <IconButton
                size="sm"
                icon="close"
                label={t("settings.close")}
                onPress={() => findOpen.set(false)}
              />
            </View>
          </If>

          <View class="flex-1 min-h-0 bg-background">
            <Editor
              ref={bindRef}
              class="flex-1 min-h-0"
              value={chartText()}
              language="simai"
              lineNumbers={true}
              activeLine={true}
              autoClose={true}
              softWrap={settings().editor_soft_wrap}
              fontSize={settings().editor_font_size}
              lineHeight={Math.round(settings().editor_font_size * 1.5)}
              scrollbarInset={{ right: 10, bottom: 10 }}
              search={searchProp()}
              diagnostics={editorDiags()}
              decorations={editorDecorations()}
              onChange={(val: unknown) => {
                const text =
                  typeof val === "string"
                    ? val
                    : ((val as { value?: string } | null)?.value ?? "");
                void updateChartText(text);
              }}
              onSelectionChange={(ev: unknown) => {
                const selections = Array.isArray(ev)
                  ? ev
                  : ((ev as { selections?: { head: { line: number; column: number } }[] } | null)
                      ?.selections ?? []);
                if (selections.length > 0) {
                  const head = selections[selections.length - 1].head;
                  void updateCursor(head.line, head.column);
                  const selText = editorApi?.selectedText() ?? "";
                  void updateSelectionSummary(selText);
                }
              }}
            />
          </View>
        </View>
      </ResizablePanel>

      <ResizablePanel size={212} minSize={152} maxSize={380} visible={showBottom()}>
        <View class="flex-1 min-h-0 flex-col border-t border-border bg-card">
          <TabBar
            tabs={[
              { value: "waveform", label: t("dock.waveform") },
              {
                value: "logs",
                label: t("dock.logs"),
                badge: logs().length > 0 ? String(logs().length) : undefined,
              },
            ]}
            value={bottomTab()}
            onChange={(v) => bottomTab.set(v)}
            trailing={
              <If when={bottomTab() === "waveform"}>
                <View class="flex-row items-center gap-0.5 shrink-0">
                  <IconButton
                    size="sm"
                    icon="zoomOut"
                    label="-"
                    onPress={() =>
                      timelineZoom.set(Math.max(1, Number((timelineZoom() / 1.5).toFixed(2))))
                    }
                  />
                  <Text class="text-[12px] font-mono font-medium text-foreground min-w-7 text-center">
                    {`${timelineZoom().toFixed(1)}x`}
                  </Text>
                  <IconButton
                    size="sm"
                    icon="zoomIn"
                    label="+"
                    onPress={() =>
                      timelineZoom.set(Math.min(32, Number((timelineZoom() * 1.5).toFixed(2))))
                    }
                  />
                  <ActionButton
                    size="sm"
                    class="h-7 px-1.5"
                    label="A"
                    onPress={() => {
                      const cur = playheadSec();
                      const prev = loopRange();
                      const end = prev && prev[1] > cur + 0.1 ? prev[1] : cur + 4;
                      void setLoop([cur, end]);
                    }}
                  />
                  <ActionButton
                    size="sm"
                    class="h-7 px-1.5"
                    label="B"
                    onPress={() => {
                      const cur = playheadSec();
                      const prev = loopRange();
                      const start = prev && prev[0] < cur - 0.1 ? prev[0] : Math.max(0, cur - 4);
                      void setLoop([start, cur]);
                    }}
                  />
                  <If when={loopRange() !== null}>
                    <IconButton
                      size="sm"
                      icon="close"
                      label={t("dock.clearLoop")}
                      onPress={() => { void setLoop(null); }}
                    />
                  </If>
                  <IconButton
                    size="sm"
                    icon="locate"
                    label={t("dock.jumpCode")}
                    onPress={() => { void jumpEditorToTime(playheadSec()); }}
                  />
                </View>
              </If>
            }
          />

          <If
            when={bottomTab() === "waveform"}
            else={
              <Scroll class="flex-1 min-h-0 bg-background">
                <View class="p-3 flex-col gap-1.5">
                  <If
                    when={logs().length > 0}
                    else={
                      <Text class="text-[13px] text-muted-foreground">
                        {t("dock.noLogs")}
                      </Text>
                    }
                  >
                    <Each of={logs()} key={(l) => l.id}>
                      {(item) => (
                        <View class="flex-row items-center gap-2.5 py-1 border-b border-border/50">
                          <View class="px-1.5 h-5 rounded-[4px] bg-muted border border-border items-center justify-center">
                            <Text class="text-[11px] font-mono font-semibold text-muted-foreground">
                              {item().tag}
                            </Text>
                          </View>
                          <Text class="text-[13px] text-foreground flex-1">
                            {item().message}
                          </Text>
                        </View>
                      )}
                    </Each>
                  </If>
                </View>
              </Scroll>
            }
          >
            <TimelineCanvas />
          </If>
        </View>
      </ResizablePanel>
    </ResizablePanelGroup>
  );
}
