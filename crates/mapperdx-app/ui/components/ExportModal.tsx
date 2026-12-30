import { Text, View } from "nsh";
import { t } from "../i18n";
import {
  cancelVideoExport,
  encoderProbe,
  exportOpen,
  exportStatus,
  exportWavDialog,
  formatTimecode,
  loopRange,
  patchSettings,
  settings,
  startVideoExportDialog,
} from "../store";
import type { AccelPreference, VideoCodec } from "../types";
import {
  ActionButton,
  ModalShell,
  SectionHeader,
  SegmentedControl,
  SliderRow,
  SurfaceCard,
  SwitchRow,
} from "./Primitives";

type AspectId = "1:1" | "4:3" | "16:9" | "9:16";
type QualityId = "720p" | "1080p" | "1440p";

function inferAspect(w: number, h: number): AspectId {
  const ratio = Math.max(1, w) / Math.max(1, h);
  if (Math.abs(ratio - 1.0) < 0.12) return "1:1";
  if (Math.abs(ratio - 4 / 3) < 0.18) return "4:3";
  if (ratio < 0.85) return "9:16";
  return "16:9";
}

function inferQuality(w: number, h: number): QualityId {
  const short = Math.min(w, h);
  if (short <= 840) return "720p";
  if (short <= 1260) return "1080p";
  return "1440p";
}

function resolveDimensions(aspect: AspectId, quality: QualityId): [number, number] {
  const base = quality === "720p" ? 720 : quality === "1440p" ? 1440 : 1080;
  if (aspect === "1:1") return [base, base];
  if (aspect === "4:3") return [Math.floor((base * 4) / 3) & ~1, base];
  if (aspect === "9:16") return [base, Math.floor((base * 16) / 9) & ~1];
  return [Math.floor((base * 16) / 9) & ~1, base];
}

export function ExportModal() {
  const cfg = () => settings().export;
  const probe = () => encoderProbe();
  const status = () => exportStatus();
  const running = () => status().state === "running";

  const curAspect = () => inferAspect(cfg().width, cfg().height);
  const curQuality = () => inferQuality(cfg().width, cfg().height);

  const setDims = (aspect: AspectId, quality: QualityId) => {
    const [w, h] = resolveDimensions(aspect, quality);
    void patchSettings((s) => {
      s.export.width = w;
      s.export.height = h;
    });
  };

  const progressPct = () => {
    const st = status();
    if (st.state !== "running") return 0;
    return Math.min(100, Math.round((st.rendered / Math.max(1, st.total)) * 100));
  };

  const rangeText = () => {
    const lr = loopRange();
    if (!lr) return t("export.fullChart");
    return `${formatTimecode(lr[0])} – ${formatTimecode(lr[1])}`;
  };

  const backendStatusText = () => {
    const p = probe();
    if (!p.ffmpeg_available) return t("export.ffmpegMissing");
    if (p.backend === "linked") return t("export.ffmpegLinkedReady");
    return t("export.ffmpegBinaryReady");
  };

  return (
    <If when={exportOpen()}>
      <ModalShell
        title={t("export.title")}
        width={680}
        height={640}
        onClose={() => exportOpen.set(false)}
        footer={
          <>
            <ActionButton
              variant="tonal"
              icon="music"
              label={t("export.wavBtn")}
              onPress={() => { void exportWavDialog(); }}
            />
            <If
              when={!running()}
              else={
                <ActionButton
                  variant="danger"
                  label={t("export.cancel")}
                  onPress={() => { void cancelVideoExport(); }}
                />
              }
            >
              <ActionButton
                variant="primary"
                icon="export"
                disabled={!probe().ffmpeg_available}
                label={t("export.start")}
                onPress={() => { void startVideoExportDialog(); }}
              />
            </If>
            <ActionButton
              variant="secondary"
              label={t("settings.close")}
              onPress={() => exportOpen.set(false)}
            />
          </>
        }
      >
        <SurfaceCard>
          <View class="flex-row items-center justify-between">
            <Text class="text-[14px] font-semibold text-foreground">
              {backendStatusText()}
            </Text>
            <Text class="text-[13px] font-mono text-muted-foreground">
              {`${cfg().width}×${cfg().height} · ${t("export.encoders", { count: probe().encoders.length })}`}
            </Text>
          </View>
        </SurfaceCard>

        <View class="flex-col gap-1.5">
          <SectionHeader title={t("export.aspect")} />
          <SegmentedControl<AspectId>
            value={curAspect()}
            options={[
              { value: "1:1", label: "1:1" },
              { value: "4:3", label: "4:3" },
              { value: "16:9", label: "16:9" },
              { value: "9:16", label: "9:16" },
            ]}
            onChange={(a) => setDims(a, curQuality())}
          />
        </View>

        <View class="flex-row gap-3">
          <View class="flex-1 flex-col gap-1.5">
            <SectionHeader title={t("export.quality")} />
            <SegmentedControl<QualityId>
              value={curQuality()}
              options={[
                { value: "720p", label: "720p" },
                { value: "1080p", label: "1080p" },
                { value: "1440p", label: "1440p" },
              ]}
              onChange={(q) => setDims(curAspect(), q)}
            />
          </View>
          <View class="flex-1 flex-col gap-1.5">
            <SectionHeader title={t("export.fps")} />
            <SegmentedControl<string>
              value={String(cfg().fps)}
              options={[
                { value: "30", label: "30 fps" },
                { value: "60", label: "60 fps" },
                { value: "120", label: "120 fps" },
              ]}
              onChange={(v) => {
                void patchSettings((s) => {
                  s.export.fps = Number(v);
                });
              }}
            />
          </View>
        </View>

        <View class="flex-row gap-3">
          <View class="flex-1 flex-col gap-1.5">
            <SectionHeader title={t("export.codec")} />
            <SegmentedControl<VideoCodec>
              value={cfg().codec}
              options={[
                { value: "H264", label: "H.264" },
                { value: "H265", label: "H.265" },
                { value: "Vp9", label: "VP9" },
                { value: "Gif", label: "GIF" },
              ]}
              onChange={(v) => {
                void patchSettings((s) => {
                  s.export.codec = v;
                });
              }}
            />
          </View>
          <View class="flex-1 flex-col gap-1.5">
            <SectionHeader title={t("export.accel")} />
            <SegmentedControl<AccelPreference>
              value={cfg().accel}
              options={[
                { value: "AutoHardwareThenSoftware", label: t("export.accel.auto") },
                { value: "HardwareOnly", label: t("export.accel.hw") },
                { value: "SoftwareOnly", label: t("export.accel.sw") },
              ]}
              onChange={(v) => {
                void patchSettings((s) => {
                  s.export.accel = v;
                });
              }}
            />
          </View>
        </View>

        <SliderRow
          label={t("export.crf")}
          valueText={String(cfg().crf)}
          value={cfg().crf}
          min={10}
          max={30}
          step={1}
          onChange={(v) => {
            void patchSettings((s) => {
              s.export.crf = Math.round(v);
            });
          }}
        />

        <SurfaceCard class="gap-2">
          <View class="flex-row items-center justify-between">
            <Text class="text-[14px] text-foreground">{t("export.loopRange")}</Text>
            <Text class="text-[13px] font-mono font-medium text-foreground">{rangeText()}</Text>
          </View>
          <View class="h-px bg-border" />
          <SwitchRow
            label={t("export.hwDecode")}
            checked={cfg().hw_decode_pv}
            onChange={(v) => {
              void patchSettings((s) => {
                s.export.hw_decode_pv = v;
              });
            }}
          />
        </SurfaceCard>

        <If when={status().state === "running"}>
          <SurfaceCard class="gap-1.5">
            <View class="flex-row items-center justify-between">
              <Text class="text-[13px] text-foreground">
                {(() => {
                  const st = status();
                  if (st.state !== "running") return "";
                  return t("export.running", {
                    rendered: st.rendered,
                    total: st.total,
                    fps: st.fps.toFixed(1),
                  });
                })()}
              </Text>
              <Text class="text-[13px] font-mono font-semibold text-foreground">
                {`${progressPct()}%`}
              </Text>
            </View>
            <View class="h-1.5 rounded-[2px] bg-muted overflow-hidden">
              <View
                class="h-full rounded-[2px] bg-foreground"
                style={{ width: `${progressPct()}%` }}
              />
            </View>
            <If when={(() => { const st = status(); return st.state === "running" && Boolean(st.stage || st.encoder); })()}>
              <Text class="text-[12px] font-mono text-muted-foreground">
                {(() => {
                  const st = status();
                  if (st.state !== "running") return "";
                  return [st.stage, st.encoder].filter(Boolean).join(" · ");
                })()}
              </Text>
            </If>
          </SurfaceCard>
        </If>

        <If when={status().state === "done"}>
          <View class="p-3 rounded-[8px] bg-secondary border border-input">
            <Text class="text-[13px] font-medium text-foreground">
              {(() => {
                const st = status();
                if (st.state !== "done") return "";
                return t("export.done", {
                  sec: st.elapsedSec.toFixed(1),
                  encoder: st.encoder,
                });
              })()}
            </Text>
          </View>
        </If>

        <If when={status().state === "failed"}>
          <View class="p-3 rounded-[8px] bg-destructive/12 border border-destructive/45">
            <Text class="text-[13px] font-medium text-destructive">
              {(() => {
                const st = status();
                if (st.state !== "failed") return "";
                return t("export.failed", { message: st.message });
              })()}
            </Text>
          </View>
        </If>
      </ModalShell>
    </If>
  );
}
