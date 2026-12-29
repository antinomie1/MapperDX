import { Canvas, Overlay, Scroll, signal, Text, View } from "nsh";
import { Button, Input, Switch } from "nsh/base";
import { settings } from "../store";
import { canvasPalette } from "../theme";
import { Icon, type IconName } from "./Icons";

export type ButtonVariant = "primary" | "secondary" | "tonal" | "ghost" | "danger";

interface ActionButtonProps {
  label: string;
  icon?: IconName;
  variant?: ButtonVariant;
  size?: "sm" | "md";
  disabled?: boolean;
  class?: string;
  onPress: () => void;
}

/** 统一动作按钮（克制圆角 6px，深浅中性层次 + 高对比主 CTA）。 */
export function ActionButton(props: ActionButtonProps) {
  const variant = () => props.variant ?? "secondary";
  const isSm = () => props.size === "sm";

  const cls = () => {
    const dim = isSm() ? "h-8 px-2.5 gap-1.5" : "h-9 px-3.5 gap-2";
    const v = variant();
    let tone =
      "bg-secondary text-secondary-foreground border border-border hover:bg-accent active:opacity-85";
    if (v === "primary") {
      tone =
        "bg-primary text-primary-foreground border border-primary hover:opacity-90 active:opacity-80";
    } else if (v === "tonal") {
      tone =
        "bg-popover text-foreground border border-input hover:bg-accent active:opacity-85";
    } else if (v === "danger") {
      tone =
        "bg-destructive text-destructive-foreground border border-destructive hover:opacity-90 active:opacity-80";
    } else if (v === "ghost") {
      tone =
        "bg-transparent text-foreground border border-transparent hover:bg-accent active:opacity-85";
    }
    return `inline-flex flex-row items-center justify-center rounded-[6px] ${dim} ${tone} transition-colors disabled:opacity-40 ${props.class ?? ""}`;
  };

  const iconTone = () => {
    const v = variant();
    if (v === "primary" || v === "danger") return "primary-foreground" as const;
    return "foreground" as const;
  };

  const textCls = () => {
    const v = variant();
    const sz = isSm() ? "text-[13px]" : "text-[14px]";
    if (v === "primary" || v === "danger") return `${sz} font-semibold text-primary-foreground`;
    return `${sz} font-medium text-foreground`;
  };

  return (
    <Button class={cls()} disabled={props.disabled ?? false} onPress={props.onPress}>
      <If when={Boolean(props.icon)}>
        <Icon name={props.icon!} size={isSm() ? 15 : 16} tone={iconTone()} />
      </If>
      <Text class={textCls()}>{props.label}</Text>
    </Button>
  );
}

interface IconButtonProps {
  icon: IconName;
  label: string;
  active?: boolean;
  disabled?: boolean;
  size?: "sm" | "md";
  onPress: () => void;
}

/** 图标工具按钮（克制 6px 圆角，激活态采用中性浮层与细描边）。 */
export function IconButton(props: IconButtonProps) {
  const cls = () => {
    const dim = props.size === "sm" ? "size-8" : "size-9";
    const bg = props.active
      ? "bg-accent border border-input hover:bg-accent"
      : "bg-transparent border border-transparent hover:bg-accent";
    return `items-center justify-center rounded-[6px] ${dim} ${bg} transition-colors disabled:opacity-40`;
  };

  return (
    <Button
      class={cls()}
      selected={props.active ?? false}
      disabled={props.disabled ?? false}
      accessibilityLabel={props.label}
      onPress={props.onPress}
    >
      <Icon
        name={props.icon}
        size={props.size === "sm" ? 16 : 18}
        tone={props.active ? "foreground" : "muted"}
      />
    </Button>
  );
}

interface ToggleButtonProps {
  label: string;
  active: boolean;
  disabled?: boolean;
  onPress: () => void;
}

/** 布尔开关按钮（无彩色圆点，激活态为清晰的中性抬升表面与细边框）。 */
export function ToggleButton(props: ToggleButtonProps) {
  const cls = () => {
    if (props.disabled) {
      return "h-8 px-2.5 rounded-[6px] border border-border bg-muted opacity-40 flex-row items-center justify-center";
    }
    if (props.active) {
      return "h-8 px-2.5 rounded-[6px] border border-foreground/30 bg-foreground/10 hover:bg-foreground/15 flex-row items-center justify-center transition-colors";
    }
    return "h-8 px-2.5 rounded-[6px] border border-border bg-background hover:bg-secondary flex-row items-center justify-center transition-colors";
  };

  return (
    <Button
      class={cls()}
      selected={props.active}
      disabled={props.disabled ?? false}
      onPress={props.onPress}
    >
      <Text
        class={
          props.active && !props.disabled
            ? "text-[13px] font-semibold text-foreground"
            : "text-[13px] font-medium text-muted-foreground"
        }
      >
        {props.label}
      </Text>
    </Button>
  );
}

interface CycleButtonProps {
  label: string;
  value: string;
  highlighted?: boolean;
  onPress: () => void;
}

/** 多值循环选择按钮（左侧属性名 + 右侧等宽数值）。 */
export function CycleButton(props: CycleButtonProps) {
  return (
    <Button
      class={
        props.highlighted
          ? "h-8 px-2.5 rounded-[6px] border border-foreground/30 bg-foreground/8 hover:bg-foreground/14 flex-row items-center gap-1.5 transition-colors"
          : "h-8 px-2.5 rounded-[6px] border border-border bg-background hover:bg-secondary flex-row items-center gap-1.5 transition-colors"
      }
      onPress={props.onPress}
    >
      <Text class="text-[12px] text-muted-foreground">{props.label}</Text>
      <Text class="text-[13px] font-semibold font-mono text-foreground">
        {props.value}
      </Text>
    </Button>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
}

interface SegmentedControlProps<T extends string> {
  options: SegmentOption<T>[];
  value: T;
  onChange: (val: T) => void;
}

/** 统一分段单选控件（嵌套圆角：外槽 8px / 内项 6px）。 */
export function SegmentedControl<T extends string>(props: SegmentedControlProps<T>) {
  return (
    <View class="flex-row items-center rounded-[8px] bg-muted border border-border p-0.5 gap-0.5">
      {props.options.map((opt) => (
        <Button
          class={
            props.value === opt.value
              ? "flex-1 h-8 px-2.5 rounded-[6px] bg-popover border border-input items-center justify-center transition-colors"
              : "flex-1 h-8 px-2.5 rounded-[6px] bg-transparent border border-transparent hover:bg-accent/60 items-center justify-center transition-colors"
          }
          selected={props.value === opt.value}
          onPress={() => props.onChange(opt.value)}
        >
          <Text
            class={
              props.value === opt.value
                ? "text-[13px] font-semibold text-foreground"
                : "text-[13px] font-medium text-muted-foreground"
            }
          >
            {opt.label}
          </Text>
        </Button>
      ))}
    </View>
  );
}

export interface TabOption<T extends string> {
  value: T;
  label: string;
  badge?: string;
}

interface TabBarProps<T extends string> {
  tabs: TabOption<T>[];
  value: T;
  onChange: (val: T) => void;
  trailing?: JSX.Element;
}

/** 统一标签栏（40px 栅格高度，克制 6px 圆角中性高亮，无彩色圆点）。 */
export function TabBar<T extends string>(props: TabBarProps<T>) {
  return (
    <View class="h-10 px-2.5 flex-row items-center justify-between border-b border-border bg-card">
      <View class="flex-row items-center gap-1 min-w-0">
        {props.tabs.map((tab) => {
          const active = () => props.value === tab.value;
          return (
            <Button
              class={
                active()
                  ? "h-7 px-2.5 rounded-[6px] bg-accent border border-input flex-row items-center gap-1.5 transition-colors"
                  : "h-7 px-2.5 rounded-[6px] bg-transparent border border-transparent hover:bg-secondary flex-row items-center gap-1.5 transition-colors"
              }
              selected={active()}
              onPress={() => props.onChange(tab.value)}
            >
              <Text
                class={
                  active()
                    ? "text-[13px] font-semibold text-foreground"
                    : "text-[13px] font-medium text-muted-foreground"
                }
              >
                {tab.label}
              </Text>
              <If when={Boolean(tab.badge)}>
                <View class="px-1.5 h-4 rounded-[4px] bg-muted border border-border items-center justify-center">
                  <Text class="text-[11px] font-mono font-semibold text-foreground">
                    {tab.badge}
                  </Text>
                </View>
              </If>
            </Button>
          );
        })}
      </View>
      <If when={Boolean(props.trailing)}>
        <View class="flex-row items-center gap-1">{props.trailing}</View>
      </If>
    </View>
  );
}

interface PanelHeaderProps {
  title: string;
  subtitle?: string;
  trailing?: JSX.Element;
}

export function PanelHeader(props: PanelHeaderProps) {
  return (
    <View class="h-10 px-3 flex-row items-center justify-between border-b border-border bg-card">
      <View class="flex-row items-center gap-2 min-w-0">
        <Text class="text-[14px] font-semibold text-foreground">{props.title}</Text>
        <If when={Boolean(props.subtitle)}>
          <Text class="text-[12px] font-mono text-muted-foreground">{props.subtitle}</Text>
        </If>
      </View>
      <If when={Boolean(props.trailing)}>
        <View class="flex-row items-center gap-1">{props.trailing}</View>
      </If>
    </View>
  );
}

export function SectionHeader(props: { title: string; trailing?: JSX.Element }) {
  return (
    <View class="flex-row items-center justify-between">
      <Text class="text-[13px] font-semibold text-muted-foreground">{props.title}</Text>
      <If when={Boolean(props.trailing)}>{props.trailing}</If>
    </View>
  );
}

export function SurfaceCard(props: { class?: string; children?: JSX.Element }) {
  return (
    <View
      class={`p-3 rounded-[8px] bg-background border border-border flex-col gap-2.5 ${props.class ?? ""}`}
    >
      {props.children}
    </View>
  );
}

interface FieldRowProps {
  label: string;
  value: string;
  placeholder?: string;
  onChange: (value: string) => void;
}

export function FieldRow(props: FieldRowProps) {
  return (
    <View class="flex-col gap-1">
      <Text class="text-[13px] font-medium text-muted-foreground">{props.label}</Text>
      <Input
        class="h-9 px-2.5 rounded-[6px] bg-background border border-input text-[14px] text-foreground focus:border-ring"
        value={props.value}
        placeholder={props.placeholder ?? ""}
        onChange={(v: unknown) =>
          props.onChange(
            typeof v === "string" ? v : ((v as { value?: string } | null)?.value ?? ""),
          )
        }
      />
    </View>
  );
}

interface SwitchRowProps {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}

export function SwitchRow(props: SwitchRowProps) {
  return (
    <View class="min-h-8 flex-row items-center justify-between gap-3">
      <Text
        class={
          props.disabled
            ? "text-[14px] text-muted-foreground opacity-50"
            : "text-[14px] text-foreground"
        }
      >
        {props.label}
      </Text>
      <Switch
        checked={props.checked}
        disabled={props.disabled ?? false}
        onChange={(v: unknown) =>
          props.onChange(
            typeof v === "boolean" ? v : Boolean((v as { checked?: boolean } | null)?.checked),
          )
        }
        trackClass="w-10 h-5 rounded-full bg-input border border-border p-0.5 checked:bg-primary checked:border-primary transition-colors disabled:opacity-40"
        thumbClass="size-4 rounded-full bg-background checked:bg-primary-foreground checked:translate-x-5 transition-transform"
      />
    </View>
  );
}

interface SliderRowProps {
  label: string;
  valueText: string;
  value: number;
  min: number;
  max: number;
  step: number;
  disabled?: boolean;
  onChange: (v: number) => void;
}

/** 基于 Responder 捕获与 Canvas 绘制的精密滑块。 */
export function SliderRow(props: SliderRowProps) {
  const widthSig = signal(240);
  const dragging = signal(false);
  const dragOriginX = signal(0);
  const dragStartFrac = signal(0);

  const frac = () => {
    const span = Math.max(1e-6, props.max - props.min);
    return Math.max(0, Math.min(1, (props.value - props.min) / span));
  };

  const commitFrac = (f: number) => {
    if (props.disabled) return;
    const clamped = Math.max(0, Math.min(1, f));
    const raw = props.min + clamped * (props.max - props.min);
    const snapped =
      props.step > 0 ? Math.round((raw - props.min) / props.step) * props.step + props.min : raw;
    const finalVal = Math.max(props.min, Math.min(props.max, Number(snapped.toFixed(4))));
    props.onChange(finalVal);
  };

  return (
    <View class="flex-col gap-1.5">
      <View class="flex-row items-center justify-between">
        <Text
          class={
            props.disabled
              ? "text-[14px] text-muted-foreground opacity-50"
              : "text-[14px] text-foreground"
          }
        >
          {props.label}
        </Text>
        <Text class="text-[13px] font-mono font-semibold text-foreground">
          {props.valueText}
        </Text>
      </View>

      <View
        class="h-6 w-full relative"
        onLayout={(ev) => {
          const w = ev?.bounds?.size?.width ?? 0;
          if (w > 4) widthSig.set(w);
        }}
        onStartShouldSetResponder={() => !props.disabled}
        onMoveShouldSetResponder={() => !props.disabled}
        onResponderGrant={(ev) => {
          if (props.disabled) return;
          const pad = 7;
          const usable = Math.max(1, widthSig() - pad * 2);
          const lx = ev?.locationX ?? 0;
          const f = Math.max(0, Math.min(1, (lx - pad) / usable));
          dragOriginX.set(ev?.pageX ?? lx);
          dragStartFrac.set(f);
          dragging.set(true);
          commitFrac(f);
        }}
        onResponderMove={(ev) => {
          if (!dragging() || props.disabled) return;
          const pad = 7;
          const usable = Math.max(1, widthSig() - pad * 2);
          const dx = (ev?.pageX ?? 0) - dragOriginX();
          commitFrac(dragStartFrac() + dx / usable);
        }}
        onResponderRelease={() => dragging.set(false)}
        onResponderTerminate={() => dragging.set(false)}
      >
        <Canvas
          class="absolute inset-0 pointer-events-none"
          draw={(cx, sz) => {
            const w = sz.width;
            const h = sz.height;
            if (w <= 4 || h <= 4) return;
            const pal = canvasPalette(settings().theme_id);
            const pad = 7;
            const railH = 4;
            const cy = h * 0.5;
            const usable = Math.max(1, w - pad * 2);
            const f = frac();
            const thumbX = pad + f * usable;

            cx.save();
            if (props.disabled) cx.globalAlpha = 0.4;

            // 轨道底槽
            cx.fillStyle = pal.scrollTrack;
            cx.beginPath();
            cx.roundRect(pad, cy - railH * 0.5, usable, railH, 2);
            cx.fill();

            // 填充段（克制暖色强调）
            const fillW = Math.max(0, thumbX - pad);
            if (fillW > 0.5) {
              cx.fillStyle = pal.accent;
              cx.beginPath();
              cx.roundRect(pad, cy - railH * 0.5, Math.min(usable, fillW), railH, 2);
              cx.fill();
            }

            // 精密中性滑块圆钮（无廉价蓝光晕）
            const r = dragging() ? 7 : 6;
            cx.fillStyle = pal.surfaceElevated;
            cx.strokeStyle = dragging() ? pal.accent : pal.primary;
            cx.lineWidth = 1.75;
            cx.beginPath();
            cx.arc(thumbX, cy, r, 0, Math.PI * 2);
            cx.fill();
            cx.stroke();

            cx.restore();
          }}
        />
      </View>
    </View>
  );
}

interface ModalShellProps {
  title: string;
  width?: number;
  height?: number;
  onClose: () => void;
  headerExtra?: JSX.Element;
  footer?: JSX.Element;
  children?: JSX.Element;
}

export function ModalShell(props: ModalShellProps) {
  return (
    <Overlay
      class="inset-0 bg-black/55 items-center justify-center p-6"
      onCancel={props.onClose}
    >
      <View
        class="rounded-[10px] bg-popover border border-border flex-col overflow-hidden"
        style={{
          width: props.width ?? 640,
          height: props.height ?? 600,
          maxWidth: "94%",
          maxHeight: "94%",
        }}
      >
        <View class="h-12 px-4 flex-row items-center justify-between border-b border-border bg-card">
          <Text class="text-[15px] font-semibold text-foreground">{props.title}</Text>
          <IconButton icon="close" label="Close" size="sm" onPress={props.onClose} />
        </View>
        <If when={Boolean(props.headerExtra)}>
          <View>{props.headerExtra}</View>
        </If>
        <Scroll class="flex-1 min-h-0">
          <View class="p-4 flex-col gap-3">{props.children}</View>
        </Scroll>
        <If when={Boolean(props.footer)}>
          <View class="h-14 px-4 flex-row items-center justify-end gap-2 border-t border-border bg-card">
            {props.footer}
          </View>
        </If>
      </View>
    </Overlay>
  );
}
