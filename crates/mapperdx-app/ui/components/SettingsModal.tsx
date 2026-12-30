import { Text, View } from "nsh";
import { t } from "../i18n";
import {
  fileBaseName,
  openExternalUrl,
  patchSettings,
  pickCustomSfxFolder,
  pickCustomSkinFolder,
  settings,
  settingsOpen,
  settingsTab,
} from "../store";
import type {
  CenterDisplayMode,
  FfmpegBackend,
  FireworkStyle,
  JudgeLineStyle,
  SkinPreset,
} from "../types";
import {
  ActionButton,
  FieldRow,
  ModalShell,
  SectionHeader,
  SegmentedControl,
  SliderRow,
  SurfaceCard,
  SwitchRow,
  TabBar,
} from "./Primitives";

export function SettingsModal() {
  const cfg = () => settings();

  return (
    <If when={settingsOpen()}>
      <ModalShell
        title={t("settings.title")}
        width={660}
        height={620}
        onClose={() => settingsOpen.set(false)}
        headerExtra={
          <TabBar
            tabs={[
              { value: "general", label: t("settings.tab.general") },
              { value: "player", label: t("settings.tab.player") },
              { value: "audio", label: t("settings.tab.audio") },
              { value: "muri", label: t("settings.tab.muri") },
              { value: "export", label: t("settings.tab.export") },
              { value: "about", label: t("settings.tab.about") },
            ]}
            value={settingsTab()}
            onChange={(v) => settingsTab.set(v)}
          />
        }
        footer={
          <ActionButton
            variant="primary"
            label={t("settings.close")}
            onPress={() => settingsOpen.set(false)}
          />
        }
      >
        <If when={settingsTab() === "general"}>
          <View class="flex-col gap-4">
            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.theme")} />
              <SegmentedControl<"dark" | "light">
                value={cfg().theme_id}
                options={[
                  { value: "dark", label: t("settings.theme.dark") },
                  { value: "light", label: t("settings.theme.light") },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.theme_id = v;
                  });
                }}
              />
            </View>

            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.language")} />
              <SegmentedControl<"zh-CN" | "en-US">
                value={cfg().locale}
                options={[
                  { value: "zh-CN", label: "简体中文" },
                  { value: "en-US", label: "English" },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.locale = v;
                  });
                }}
              />
            </View>

            <SurfaceCard>
              <SwitchRow
                label={t("settings.alpha")}
                checked={cfg().enable_alpha_syntax}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.enable_alpha_syntax = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.autoMuri")}
                checked={cfg().auto_muri_analysis}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.auto_muri_analysis = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.softWrap")}
                checked={cfg().editor_soft_wrap}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.editor_soft_wrap = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.swapLayout")}
                checked={cfg().swap_layout}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.swap_layout = v;
                  });
                }}
              />
            </SurfaceCard>

            <SliderRow
              label={t("settings.editorFontSize")}
              valueText={`${Math.round(cfg().editor_font_size)} px`}
              value={cfg().editor_font_size}
              min={12}
              max={24}
              step={1}
              onChange={(v) => {
                void patchSettings((s) => {
                  s.editor_font_size = v;
                });
              }}
            />
          </View>
        </If>

        <If when={settingsTab() === "player"}>
          <View class="flex-col gap-4">
            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.skinPreset")} />
              <SegmentedControl<SkinPreset>
                value={cfg().player.skin_preset}
                options={[
                  { value: "Dx", label: "DX" },
                  { value: "Sd", label: "SD" },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.skin_preset = v;
                  });
                }}
              />
            </View>

            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.customSkin")} />
              <View class="flex-row items-center gap-2">
                <View class="flex-1 h-9 px-2.5 rounded-[6px] bg-background border border-border justify-center">
                  <Text class="text-[13px] font-mono text-muted-foreground">
                    {fileBaseName(cfg().player.custom_skin_dir) ?? t("settings.default")}
                  </Text>
                </View>
                <ActionButton
                  size="sm"
                  label={t("settings.choose")}
                  onPress={() => { void pickCustomSkinFolder(); }}
                />
                <If when={cfg().player.custom_skin_dir !== null}>
                  <ActionButton
                    size="sm"
                    variant="ghost"
                    label={t("settings.reset")}
                    onPress={() => {
                      void patchSettings((s) => {
                        s.player.custom_skin_dir = null;
                      });
                    }}
                  />
                </If>
              </View>
            </View>

            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.judgeLine")} />
              <SegmentedControl<JudgeLineStyle>
                value={cfg().player.judge_line_style}
                options={[
                  { value: "Default", label: t("settings.judgeLine.default") },
                  { value: "SensorArea", label: t("settings.judgeLine.sensor") },
                  { value: "Magical", label: t("settings.judgeLine.magical") },
                  { value: "Hidden", label: t("settings.judgeLine.hidden") },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.judge_line_style = v;
                  });
                }}
              />
            </View>

            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.centerDisplay")} />
              <SegmentedControl<CenterDisplayMode>
                value={cfg().player.center_display}
                options={[
                  { value: "Off", label: t("player.center.off") },
                  { value: "Combo", label: t("player.center.combo") },
                  { value: "Achievement", label: t("player.center.acc") },
                  { value: "DxScore", label: t("player.center.dx") },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.center_display = v;
                  });
                }}
              />
            </View>

            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.fireworkStyle")} />
              <SegmentedControl<FireworkStyle>
                value={cfg().player.firework_style}
                options={[
                  { value: "Standard", label: t("settings.firework.standard") },
                  { value: "Modern", label: t("settings.firework.modern") },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.firework_style = v;
                  });
                }}
              />
            </View>

            <SurfaceCard>
              <SliderRow
                label={t("settings.noteSpeed")}
                valueText={cfg().player.note_speed.toFixed(1)}
                value={cfg().player.note_speed}
                min={1}
                max={10}
                step={0.5}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.note_speed = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.touchSpeed")}
                valueText={cfg().player.touch_speed.toFixed(1)}
                value={cfg().player.touch_speed}
                min={1}
                max={10}
                step={0.5}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.touch_speed = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.noteScale")}
                valueText={`${Math.round(cfg().player.note_scale * 100)}%`}
                value={cfg().player.note_scale}
                min={0.6}
                max={1.4}
                step={0.05}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.note_scale = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.bgInner")}
                valueText={`${Math.round(cfg().player.background_brightness_inner * 100)}%`}
                value={cfg().player.background_brightness_inner}
                min={0}
                max={1}
                step={0.05}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.background_brightness_inner = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.bgOuter")}
                valueText={`${Math.round(cfg().player.background_brightness_outer * 100)}%`}
                value={cfg().player.background_brightness_outer}
                min={0}
                max={1}
                step={0.05}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.background_brightness_outer = v;
                  });
                }}
              />
            </SurfaceCard>

            <SurfaceCard>
              <SwitchRow
                label={t("settings.guideArcs")}
                checked={cfg().player.show_guide_arcs}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.show_guide_arcs = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.touchGrid")}
                checked={cfg().player.show_touch_grid}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.show_touch_grid = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.judgeText")}
                checked={cfg().player.show_judge_text}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.show_judge_text = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.slideJudge")}
                checked={cfg().player.show_slide_judge}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.show_slide_judge = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.slideShrink")}
                checked={cfg().player.slide_shrink_animation}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.slide_shrink_animation = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.muriOverlay")}
                checked={cfg().player.show_muri_overlay}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.player.show_muri_overlay = v;
                  });
                }}
              />
            </SurfaceCard>
          </View>
        </If>

        <If when={settingsTab() === "audio"}>
          <View class="flex-col gap-4">
            <SurfaceCard>
              <SliderRow
                label={t("settings.bgmVolume")}
                valueText={`${Math.round(cfg().audio.bgm_volume * 100)}%`}
                value={cfg().audio.bgm_volume}
                min={0}
                max={1}
                step={0.05}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.audio.bgm_volume = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.sfxVolume")}
                valueText={`${Math.round(cfg().audio.sfx_volume * 100)}%`}
                value={cfg().audio.sfx_volume}
                min={0}
                max={1}
                step={0.05}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.audio.sfx_volume = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.audioOffset")}
                valueText={`${Math.round(cfg().audio.offset_ms)} ms`}
                value={cfg().audio.offset_ms}
                min={-200}
                max={200}
                step={5}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.audio.offset_ms = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.playbackRate")}
                valueText={`${cfg().audio.playback_rate.toFixed(2)}x`}
                value={cfg().audio.playback_rate}
                min={0.25}
                max={2.0}
                step={0.05}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.audio.playback_rate = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.muted")}
                checked={cfg().audio.muted}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.audio.muted = v;
                  });
                }}
              />
            </SurfaceCard>

            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.customSfx")} />
              <View class="flex-row items-center gap-2">
                <View class="flex-1 h-9 px-2.5 rounded-[6px] bg-background border border-border justify-center">
                  <Text class="text-[13px] font-mono text-muted-foreground">
                    {fileBaseName(cfg().custom_sfx_dir) ?? t("settings.default")}
                  </Text>
                </View>
                <ActionButton
                  size="sm"
                  label={t("settings.choose")}
                  onPress={() => { void pickCustomSfxFolder(); }}
                />
                <If when={cfg().custom_sfx_dir !== null}>
                  <ActionButton
                    size="sm"
                    variant="ghost"
                    label={t("settings.reset")}
                    onPress={() => {
                      void patchSettings((s) => {
                        s.custom_sfx_dir = null;
                      });
                    }}
                  />
                </If>
              </View>
            </View>
          </View>
        </If>

        <If when={settingsTab() === "muri"}>
          <View class="flex-col gap-4">
            <SurfaceCard>
              <SwitchRow
                label={t("settings.muriDynamic")}
                checked={cfg().muri.enable_dynamic}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.muri.enable_dynamic = v;
                  });
                }}
              />
              <SwitchRow
                label={t("settings.muriWifiC")}
                checked={cfg().muri.wifi_need_c}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.muri.wifi_need_c = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.muriTapOnSlide")}
                valueText={`${Math.round(cfg().muri.static_tap_on_slide_ms)} ms`}
                value={cfg().muri.static_tap_on_slide_ms}
                min={80}
                max={300}
                step={10}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.muri.static_tap_on_slide_ms = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.muriSlideHead")}
                valueText={`${Math.round(cfg().muri.slide_head_tap_ms)} ms`}
                value={cfg().muri.slide_head_tap_ms}
                min={60}
                max={250}
                step={10}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.muri.slide_head_tap_ms = v;
                  });
                }}
              />
              <SliderRow
                label={t("settings.muriHandRadius")}
                valueText={`${Math.round(cfg().muri.hand_radius_px)} px`}
                value={cfg().muri.hand_radius_px}
                min={10}
                max={60}
                step={2}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.muri.hand_radius_px = v;
                  });
                }}
              />
            </SurfaceCard>
          </View>
        </If>

        <If when={settingsTab() === "export"}>
          <View class="flex-col gap-4">
            <View class="flex-col gap-2">
              <SectionHeader title={t("settings.ffmpegBackend")} />
              <SegmentedControl<FfmpegBackend>
                value={cfg().export.ffmpeg_backend ?? "Auto"}
                options={[
                  { value: "Auto", label: t("settings.ffmpegBackend.auto") },
                  { value: "Linked", label: t("settings.ffmpegBackend.linked") },
                  { value: "Binary", label: t("settings.ffmpegBackend.binary") },
                ]}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.export.ffmpeg_backend = v;
                  });
                }}
              />
            </View>
            <SurfaceCard>
              <FieldRow
                label={t("settings.ffmpegPath")}
                value={cfg().export.ffmpeg_bin}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.export.ffmpeg_bin = v;
                  });
                }}
              />
              <SwitchRow
                label={t("export.hwDecode")}
                checked={cfg().export.hw_decode_pv}
                onChange={(v) => {
                  void patchSettings((s) => {
                    s.export.hw_decode_pv = v;
                  });
                }}
              />
            </SurfaceCard>
          </View>
        </If>

        <If when={settingsTab() === "about"}>
          <View class="flex-col gap-4">
            <SurfaceCard class="gap-2">
              <View class="flex-row items-baseline justify-between">
                <Text class="text-[20px] font-bold tracking-tight text-foreground">
                  MapperDX
                </Text>
                <Text class="text-[12px] font-mono text-muted-foreground">
                  v0.1.0
                </Text>
              </View>
              <Text class="text-[13px] text-muted-foreground">
                {t("about.description")}
              </Text>
            </SurfaceCard>

            <View class="flex-col gap-2">
              <SectionHeader title={t("about.info")} />
              <SurfaceCard class="gap-2.5">
                <View class="flex-row items-center justify-between">
                  <Text class="text-[13px] text-muted-foreground">{t("about.author")}</Text>
                  <Text class="text-[13px] font-mono text-foreground">antinomie1</Text>
                </View>
                <View class="flex-row items-center justify-between">
                  <Text class="text-[13px] text-muted-foreground">{t("about.license")}</Text>
                  <Text class="text-[13px] font-mono text-foreground">GPL-3.0</Text>
                </View>
                <View class="flex-row items-center justify-between">
                  <Text class="text-[13px] text-muted-foreground">{t("about.stack")}</Text>
                  <Text class="text-[13px] font-mono text-foreground">Rust · nsh · wgpu</Text>
                </View>
                <View class="flex-row items-center justify-between pt-1 border-t border-border">
                  <Text class="text-[13px] text-muted-foreground">{t("about.repo")}</Text>
                  <ActionButton
                    size="sm"
                    variant="tonal"
                    icon="github"
                    label="antinomie1/MapperDX"
                    onPress={() => {
                      void openExternalUrl("https://github.com/antinomie1/MapperDX");
                    }}
                  />
                </View>
              </SurfaceCard>
            </View>
          </View>
        </If>
      </ModalShell>
    </If>
  );
}
