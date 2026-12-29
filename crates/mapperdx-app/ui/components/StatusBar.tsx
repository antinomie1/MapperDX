import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { t } from "../i18n";
import {
  cursorCol,
  cursorLine,
  diagnostics,
  metadata,
  selectionBeats,
  selectionCommas,
  settings,
  showSidebar,
  sidebarSection,
  stats,
  toggleAlphaSyntax,
} from "../store";
import { Icon } from "./Icons";

export function StatusBar() {
  const alpha = () => settings().enable_alpha_syntax;
  const issueCount = () => diagnostics().length;
  const bpmText = () => metadata().wholeBpm.trim() || "—";

  return (
    <View class="h-8 px-3 flex-row items-center justify-between border-t border-border bg-card">
      <View class="flex-row items-center gap-2">
        <Button
          class="h-6 px-2 rounded-[6px] hover:bg-accent flex-row items-center gap-1.5 transition-colors"
          onPress={() => {
            sidebarSection.set("diagnostics");
            showSidebar.set(true);
          }}
        >
          <Icon
            name="alert"
            size={14}
            tone={issueCount() > 0 ? "destructive" : "muted"}
          />
          <Text
            class={
              issueCount() > 0
                ? "text-[12px] font-mono font-semibold text-destructive"
                : "text-[12px] font-mono text-muted-foreground"
            }
          >
            {t("status.problems", { count: issueCount() })}
          </Text>
        </Button>

        <View class="h-3.5 w-px bg-border" />

        <Text class="text-[12px] font-mono text-muted-foreground px-1">
          {t("status.notes", { count: stats().total_notes })}
        </Text>

        <View class="h-3.5 w-px bg-border" />

        <Text class="text-[12px] font-mono text-muted-foreground px-1">
          {`BPM ${bpmText()}`}
        </Text>

        <If when={selectionCommas() > 0}>
          <View class="h-3.5 w-px bg-border" />
          <View class="h-5 px-2 rounded-[4px] bg-secondary border border-border items-center justify-center">
            <Text class="text-[12px] font-mono font-medium text-foreground">
              {t("status.selBeats", {
                commas: selectionCommas(),
                beats: selectionBeats().toFixed(2),
              })}
            </Text>
          </View>
        </If>
      </View>

      <View class="flex-row items-center gap-2">
        <Text class="text-[12px] font-mono text-muted-foreground px-1">
          {t("status.lineCol", { line: cursorLine(), col: cursorCol() })}
        </Text>

        <Button
          class={
            alpha()
              ? "h-6 px-2.5 rounded-[6px] bg-foreground/12 border border-foreground/30 hover:bg-foreground/18 flex-row items-center gap-1.5 transition-colors"
              : "h-6 px-2.5 rounded-[6px] bg-transparent border border-border hover:bg-secondary flex-row items-center gap-1.5 transition-colors"
          }
          onPress={() => { void toggleAlphaSyntax(); }}
        >
          <Icon
            name="sparkle"
            size={12}
            tone={alpha() ? "foreground" : "muted"}
          />
          <Text
            class={
              alpha()
                ? "text-[12px] font-semibold text-foreground"
                : "text-[12px] font-medium text-muted-foreground"
            }
          >
            {alpha() ? t("status.alphaOn") : t("status.alphaOff")}
          </Text>
        </Button>
      </View>
    </View>
  );
}
