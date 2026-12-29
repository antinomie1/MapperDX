import { signal, Text, View } from "nsh";
import { t } from "../i18n";
import {
  activeDifficulty,
  coverModalOpen,
  difficulties,
  durationSec,
  exportCoverPngDialog,
  formatTimecode,
  metadata,
  playheadSec,
} from "../store";
import {
  ActionButton,
  ModalShell,
  SectionHeader,
  SegmentedControl,
  SliderRow,
  SurfaceCard,
} from "./Primitives";

type CoverPreset = "1280x720" | "1920x1080" | "1080x1080";

const PRESET_DIMS: Record<CoverPreset, [number, number]> = {
  "1280x720": [1280, 720],
  "1920x1080": [1920, 1080],
  "1080x1080": [1080, 1080],
};

export function CoverModal() {
  const preset = signal<CoverPreset>("1280x720");
  const snapSec = signal<number | null>(null);

  const effectiveTime = () => snapSec() ?? playheadSec();
  const diffText = () => {
    const d = difficulties().find((x) => x.slot === activeDifficulty());
    return d ? (d.level ? `${d.label} ${d.level}` : d.label) : "MASTER";
  };

  return (
    <If when={coverModalOpen()}>
      <ModalShell
        title={t("cover.title")}
        width={560}
        height={450}
        onClose={() => coverModalOpen.set(false)}
        footer={
          <>
            <ActionButton
              variant="primary"
              icon="image"
              label={t("cover.exportBtn")}
              onPress={() => {
                const [width, height] = PRESET_DIMS[preset()];
                void exportCoverPngDialog({
                  width,
                  height,
                  timeSec: effectiveTime(),
                });
              }}
            />
            <ActionButton
              variant="secondary"
              label={t("settings.close")}
              onPress={() => coverModalOpen.set(false)}
            />
          </>
        }
      >
        <SurfaceCard>
          <View class="flex-row items-center justify-between">
            <View class="flex-col gap-0.5">
              <Text class="text-[15px] font-semibold text-foreground">
                {metadata().title.trim() || t("top.untitled")}
              </Text>
              <Text class="text-[13px] text-muted-foreground">
                {metadata().artist.trim() || "—"}
              </Text>
            </View>
            <View class="h-6 px-2.5 rounded-[6px] bg-secondary border border-border items-center justify-center">
              <Text class="text-[12px] font-mono font-medium text-foreground">
                {diffText()}
              </Text>
            </View>
          </View>
        </SurfaceCard>

        <View class="flex-col gap-2">
          <SectionHeader title={t("cover.size")} />
          <SegmentedControl<CoverPreset>
            value={preset()}
            options={[
              { value: "1280x720", label: "1280 × 720 (16:9)" },
              { value: "1920x1080", label: "1920 × 1080 (16:9)" },
              { value: "1080x1080", label: "1080 × 1080 (1:1)" },
            ]}
            onChange={(v) => preset.set(v)}
          />
        </View>

        <SliderRow
          label={t("cover.timestamp")}
          valueText={formatTimecode(effectiveTime())}
          value={effectiveTime()}
          min={0}
          max={Math.max(0.1, durationSec())}
          step={0.05}
          onChange={(v) => snapSec.set(v)}
        />

        <View class="flex-row items-center justify-end">
          <ActionButton
            size="sm"
            variant="tonal"
            label={t("cover.usePlayhead")}
            onPress={() => snapSec.set(playheadSec())}
          />
        </View>
      </ModalShell>
    </If>
  );
}
