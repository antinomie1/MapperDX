import { Canvas, Path2D, token } from "nsh";

export type IconName =
  | "folder"
  | "library"
  | "alert"
  | "wrench"
  | "film"
  | "music"
  | "image"
  | "save"
  | "zip"
  | "plus"
  | "trash"
  | "search"
  | "swap"
  | "sidebar"
  | "dockBottom"
  | "inspector"
  | "export"
  | "gear"
  | "play"
  | "pause"
  | "stop"
  | "stepBack"
  | "stepForward"
  | "bookmark"
  | "zoomIn"
  | "zoomOut"
  | "refresh"
  | "close"
  | "metronome"
  | "sparkle"
  | "touch"
  | "sun"
  | "moon"
  | "locate"
  | "sliders"
  | "github";

interface IconDef {
  paths: string[];
  fill?: boolean;
}

// Uniform 24x24 geometric line icons (consistent 1.65 stroke)
const ICON_DEFS: Record<IconName, IconDef> = {
  folder: {
    paths: [
      "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z",
    ],
  },
  library: {
    paths: [
      "M4 19.5V5.5A1.5 1.5 0 0 1 5.5 4h2A1.5 1.5 0 0 1 9 5.5v14",
      "M10 19.5V7.5A1.5 1.5 0 0 1 11.5 6h2A1.5 1.5 0 0 1 15 7.5v12",
      "M16 19.5V9.5A1.5 1.5 0 0 1 17.5 8h1.5a1.5 1.5 0 0 1 1.5 1.5v10",
      "M3 20h18",
    ],
  },
  alert: {
    paths: [
      "M10.3 3.9 2.4 17.5A2 2 0 0 0 4.1 20.5h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z",
      "M12 9.5v4.2",
      "M12 17h.01",
    ],
  },
  wrench: {
    paths: [
      "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.1-3.1a5.5 5.5 0 0 1-7.4 7.4l-6.6 6.6a2.1 2.1 0 1 1-3-3l6.6-6.6a5.5 5.5 0 0 1 7.4-7.4Z",
    ],
  },
  film: {
    paths: [
      "M4 5.5A1.5 1.5 0 0 1 5.5 4h13A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5Z",
      "M8 4v16",
      "M16 4v16",
      "M4 9h4",
      "M4 15h4",
      "M16 9h4",
      "M16 15h4",
    ],
  },
  music: {
    paths: [
      "M9 18V6.2a1 1 0 0 1 .8-1l9-1.8a1 1 0 0 1 1.2 1V16",
      "M9 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z",
      "M20 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z",
    ],
  },
  image: {
    paths: [
      "M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2Z",
      "M8.5 9.5a1.5 1.5 0 1 0 0-.01",
      "M20 15.5 15.5 11 7 19.5",
    ],
  },
  save: {
    paths: [
      "M5 4h11l4 4v11a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 19V5.5A1.5 1.5 0 0 1 5.5 4Z",
      "M8 4v5h7V4",
      "M8 20v-6h8v6",
    ],
  },
  zip: {
    paths: [
      "M6 3.5h8l4 4V19a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 5 19V5A1.5 1.5 0 0 1 6.5 3.5Z",
      "M11 7h2",
      "M11 10h2",
      "M11 13h2",
      "M10 16h4v2.5h-4Z",
    ],
  },
  plus: {
    paths: ["M12 5v14", "M5 12h14"],
  },
  trash: {
    paths: [
      "M4 7h16",
      "M9 7V4.8A1 1 0 0 1 10 4h4a1 1 0 0 1 1 .8V7",
      "M6.5 7 7.5 19a1.5 1.5 0 0 0 1.5 1.4h6a1.5 1.5 0 0 0 1.5-1.4L17.5 7",
      "M10 11v5",
      "M14 11v5",
    ],
  },
  search: {
    paths: [
      "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
      "M20 20l-3.8-3.8",
    ],
  },
  swap: {
    paths: [
      "M7 7h12l-3-3",
      "M17 17H5l3 3",
    ],
  },
  sidebar: {
    paths: [
      "M3.5 5.5A2 2 0 0 1 5.5 3.5h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z",
      "M9 3.5v17",
    ],
  },
  dockBottom: {
    paths: [
      "M3.5 5.5A2 2 0 0 1 5.5 3.5h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z",
      "M3.5 15h17",
    ],
  },
  inspector: {
    paths: [
      "M3.5 5.5A2 2 0 0 1 5.5 3.5h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z",
      "M15 3.5v17",
    ],
  },
  export: {
    paths: [
      "M4 7.5A2 2 0 0 1 6 5.5h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2Z",
      "M16 10l4.5-2.6v9.2L16 14Z",
    ],
  },
  gear: {
    paths: [
      "M12 15.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4Z",
      "M19.4 15a1.6 1.6 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.6 1.6 0 0 0-1.8-.3 1.6 1.6 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.6 1.6 0 0 0-1-1.5 1.6 1.6 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.6 1.6 0 0 0 .3-1.8 1.6 1.6 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.6 1.6 0 0 0 1.5-1 1.6 1.6 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.6 1.6 0 0 0 1.8.3H9a1.6 1.6 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.6 1.6 0 0 0 1 1.5 1.6 1.6 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.6 1.6 0 0 0-.3 1.8V9a1.6 1.6 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.6 1.6 0 0 0-1.5 1Z",
    ],
  },
  play: {
    paths: ["M7 5.2a1 1 0 0 1 1.5-.86l10.2 6.3a1 1 0 0 1 0 1.72l-10.2 6.3A1 1 0 0 1 7 17.8Z"],
    fill: true,
  },
  pause: {
    paths: [
      "M6.5 5.5A1.5 1.5 0 0 1 8 4h1a1.5 1.5 0 0 1 1.5 1.5v13A1.5 1.5 0 0 1 9 20H8a1.5 1.5 0 0 1-1.5-1.5Z",
      "M13.5 5.5A1.5 1.5 0 0 1 15 4h1a1.5 1.5 0 0 1 1.5 1.5v13A1.5 1.5 0 0 1 16 20h-1a1.5 1.5 0 0 1-1.5-1.5Z",
    ],
    fill: true,
  },
  stop: {
    paths: ["M6 6.5A1.5 1.5 0 0 1 7.5 5h9A1.5 1.5 0 0 1 18 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 17.5Z"],
    fill: true,
  },
  stepBack: {
    paths: ["M6 5v14", "M18 6.5 10.5 12 18 17.5Z"],
  },
  stepForward: {
    paths: ["M18 5v14", "M6 6.5 13.5 12 6 17.5Z"],
  },
  bookmark: {
    paths: ["M6.5 4.5A1.5 1.5 0 0 1 8 3h8a1.5 1.5 0 0 1 1.5 1.5V21l-5.5-3.6L6.5 21Z"],
  },
  zoomIn: {
    paths: [
      "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
      "M20 20l-3.8-3.8",
      "M11 8v6",
      "M8 11h6",
    ],
  },
  zoomOut: {
    paths: [
      "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
      "M20 20l-3.8-3.8",
      "M8 11h6",
    ],
  },
  refresh: {
    paths: [
      "M20 12a8 8 0 1 1-2.3-5.6L20 8.5",
      "M20 4v4.5h-4.5",
    ],
  },
  close: {
    paths: ["M6 6l12 12", "M18 6l-12 12"],
  },
  metronome: {
    paths: [
      "M6 20h12L14.5 4.5a1.2 1.2 0 0 0-2.3 0L6 20Z",
      "M12 15l5.5-8",
      "M9 15h6",
    ],
  },
  sparkle: {
    paths: [
      "M12 3l2.2 6.2L20.5 11.5l-6.3 2.3L12 20l-2.2-6.2L3.5 11.5l6.3-2.3Z",
    ],
  },
  touch: {
    paths: [
      "M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16Z",
      "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
      "M12 4v3",
      "M12 17v3",
      "M4 12h3",
      "M17 12h3",
    ],
  },
  sun: {
    paths: [
      "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8Z",
      "M12 3v2",
      "M12 19v2",
      "M4.9 4.9l1.4 1.4",
      "M17.7 17.7l1.4 1.4",
      "M3 12h2",
      "M19 12h2",
      "M4.9 19.1l1.4-1.4",
      "M17.7 6.3l1.4-1.4",
    ],
  },
  moon: {
    paths: [
      "M20.354 15.354A9 9 0 0 1 8.646 3.646 9.003 9.003 0 0 0 12 21a9.003 9.003 0 0 0 8.354-5.646Z",
      "M19 4v3",
      "M17.5 5.5h3",
    ],
  },
  locate: {
    paths: [
      "M12 19a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z",
      "M12 14a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z",
      "M12 2v3",
      "M12 19v3",
      "M2 12h3",
      "M19 12h3",
    ],
  },
  sliders: {
    paths: [
      "M4 7h10",
      "M18 7h2",
      "M16 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z",
      "M4 17h4",
      "M12 17h8",
      "M10 19a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z",
    ],
  },
  github: {
    paths: [
      "M15 22v-4a4.8 4.8 0 0 0-1-3.5c3 0 6-2 6-5.5.08-1.25-.27-2.48-1-3.5.28-1.15.28-2.35 0-3.5 0 0-1 0-3 1.5-2.64-.5-5.36-.5-8 0C6 2 5 2 5 2c-.3 1.15-.3 2.35 0 3.5A5.403 5.403 0 0 0 4 9c0 3.5 3 5.5 6 5.5-.39.49-.68 1.05-.85 1.65-.17.6-.22 1.23-.15 1.85v4",
      "M9 18c-4.51 2-5-2-7-2",
    ],
  },
};

const pathCache: Partial<Record<IconName, Path2D[]>> = {};

function getIconPaths(name: IconName): Path2D[] {
  let cached = pathCache[name];
  if (!cached) {
    cached = ICON_DEFS[name].paths.map((d) => new Path2D(d));
    pathCache[name] = cached;
  }
  return cached;
}

export interface IconProps {
  name: IconName;
  size?: number;
  tone?: "foreground" | "muted" | "primary" | "primary-foreground" | "destructive";
  color?: string;
}

export function Icon(props: IconProps) {
  const size = () => props.size ?? 18;
  const strokeColor = () => {
    if (props.color) return props.color;
    const tone = props.tone ?? "foreground";
    if (tone === "muted") return String(token("muted-foreground"));
    if (tone === "primary") return String(token("primary"));
    if (tone === "primary-foreground") return String(token("primary-foreground"));
    if (tone === "destructive") return String(token("destructive"));
    return String(token("foreground"));
  };

  return (
    <Canvas
      class="pointer-events-none shrink-0"
      style={{ width: size(), height: size() }}
      draw={(cx, sz) => {
        const s = Math.min(sz.width, sz.height);
        if (s <= 1) return;
        const col = strokeColor();
        const def = ICON_DEFS[props.name];
        const paths = getIconPaths(props.name);

        cx.save();
        cx.scale(s / 24, s / 24);
        cx.strokeStyle = col;
        cx.fillStyle = col;
        cx.lineWidth = 1.65;
        cx.lineCap = "round";
        cx.lineJoin = "round";

        for (let i = 0; i < paths.length; i++) {
          if (def.fill) {
            cx.fill(paths[i]);
          } else {
            cx.stroke(paths[i]);
          }
        }
        cx.restore();
      }}
    />
  );
}
