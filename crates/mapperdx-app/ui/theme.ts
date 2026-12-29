import { setColorScheme, setTheme } from "nsh";
import { Scrollbar } from "nsh/base";

export interface CanvasPalette {
  bg: string;
  surface: string;
  surfaceElevated: string;
  border: string;
  text: string;
  muted: string;
  primary: string;
  accent: string;
  accentSoft: string;
  waveFill: string;
  waveCore: string;
  waveEdge: string;
  gridBar: string;
  gridBeat: string;
  axis: string;
  loopFill: string;
  loopEdge: string;
  playhead: string;
  hoverLine: string;
  scrollTrack: string;
  scrollHandle: string;
  scrollHandleActive: string;
  scrollFill: string;
  noteTick: string;
  noteBreak: string;
  bookmark: string;
}

// Calm neutral graphite / studio paper palette (pure monochrome chrome, zero jarring accents)
const THEME_CONFIG = {
  cssVars: {
    theme: {
      radius: "6px",
      "font-sans": "Noto Sans CJK SC, Noto Sans SC, Inter, Segoe UI, sans-serif",
      "font-mono": "Noto Sans Mono CJK SC, JetBrains Mono, Consolas, monospace",
    },
    light: {
      background: "#F5F5F4",
      foreground: "#18181B",
      card: "#FFFFFF",
      "card-foreground": "#18181B",
      popover: "#FFFFFF",
      "popover-foreground": "#18181B",
      primary: "#1C1C1F",
      "primary-foreground": "#FFFFFF",
      secondary: "#ECECE9",
      "secondary-foreground": "#242428",
      muted: "#F0F0ED",
      "muted-foreground": "#686870",
      accent: "#E5E5E0",
      "accent-foreground": "#18181B",
      destructive: "#C43E32",
      "destructive-foreground": "#FFFFFF",
      border: "#DFDFDB",
      input: "#CBCBC6",
      ring: "#52525B",
    },
    dark: {
      background: "#121214",
      foreground: "#ECECEF",
      card: "#18181B",
      "card-foreground": "#ECECEF",
      popover: "#202024",
      "popover-foreground": "#ECECEF",
      primary: "#ECECEF",
      "primary-foreground": "#141416",
      secondary: "#222226",
      "secondary-foreground": "#E2E2E6",
      muted: "#1B1B1F",
      "muted-foreground": "#91919B",
      accent: "#2A2A30",
      "accent-foreground": "#F4F4F6",
      destructive: "#DC5A4E",
      "destructive-foreground": "#FFFFFF",
      border: "#28282E",
      input: "#36363E",
      ring: "#A1A1AA",
    },
  },
};

const LIGHT_CANVAS: CanvasPalette = {
  bg: "#F8F8F7",
  surface: "#EFEFEC",
  surfaceElevated: "#FFFFFF",
  border: "#DFDFDB",
  text: "#18181B",
  muted: "#686870",
  primary: "#1C1C1F",
  accent: "#27272A",
  accentSoft: "rgba(24, 24, 27, 0.10)",
  waveFill: "rgba(24, 24, 27, 0.10)",
  waveCore: "rgba(24, 24, 27, 0.24)",
  waveEdge: "rgba(24, 24, 27, 0.46)",
  gridBar: "rgba(24, 24, 27, 0.13)",
  gridBeat: "rgba(24, 24, 27, 0.05)",
  axis: "rgba(24, 24, 27, 0.14)",
  loopFill: "rgba(24, 24, 27, 0.09)",
  loopEdge: "rgba(24, 24, 27, 0.48)",
  playhead: "#18181B",
  hoverLine: "rgba(24, 24, 27, 0.34)",
  scrollTrack: "#E5E5E0",
  scrollHandle: "#B5B5AE",
  scrollHandleActive: "#52525B",
  scrollFill: "rgba(24, 24, 27, 0.07)",
  noteTick: "rgba(24, 24, 27, 0.22)",
  noteBreak: "rgba(24, 24, 27, 0.62)",
  bookmark: "#52525B",
};

const DARK_CANVAS: CanvasPalette = {
  bg: "#121214",
  surface: "#18181B",
  surfaceElevated: "#222227",
  border: "#28282E",
  text: "#ECECEF",
  muted: "#91919B",
  primary: "#ECECEF",
  accent: "#D4D4DA",
  accentSoft: "rgba(236, 236, 239, 0.14)",
  waveFill: "rgba(236, 236, 239, 0.11)",
  waveCore: "rgba(236, 236, 239, 0.24)",
  waveEdge: "rgba(236, 236, 239, 0.46)",
  gridBar: "rgba(236, 236, 239, 0.12)",
  gridBeat: "rgba(236, 236, 239, 0.05)",
  axis: "rgba(236, 236, 239, 0.13)",
  loopFill: "rgba(236, 236, 239, 0.10)",
  loopEdge: "rgba(236, 236, 239, 0.50)",
  playhead: "#ECECEF",
  hoverLine: "rgba(236, 236, 239, 0.36)",
  scrollTrack: "#222227",
  scrollHandle: "#4B4B54",
  scrollHandleActive: "#A1A1AA",
  scrollFill: "rgba(236, 236, 239, 0.08)",
  noteTick: "rgba(236, 236, 239, 0.20)",
  noteBreak: "rgba(236, 236, 239, 0.55)",
  bookmark: "#A1A1AA",
};

let themeRegistered = false;

export function applyAppTheme(themeId: string): void {
  const isLight = themeId.toLowerCase() === "light";
  if (!themeRegistered) {
    setTheme(THEME_CONFIG);
    themeRegistered = true;
  }
  setColorScheme(isLight ? "light" : "dark");
  Scrollbar.setTheme({
    mode: "always",
    minThumbLength: 36,
    vertical: {
      class: "absolute inset-y-0 right-0 w-[10px] p-[2px]",
      thumbClass: "w-full rounded-full bg-foreground/30 hover:bg-foreground/50",
    },
    horizontal: {
      class: "absolute inset-x-0 bottom-0 h-[10px] p-[2px]",
      thumbClass: "h-full rounded-full bg-foreground/30 hover:bg-foreground/50",
    },
  });
}

export function canvasPalette(themeId: string): CanvasPalette {
  return themeId.toLowerCase() === "light" ? LIGHT_CANVAS : DARK_CANVAS;
}
