export interface WincFonts {
  ui: string | Uint8Array;
  mono: string | Uint8Array;
  /** Optional CJK fallback font for Chinese/Japanese/Korean glyphs. */
  cjk?: string | Uint8Array;
}

export interface MountWincOptions {
  fonts: WincFonts;
  /** Backend server filesystem API prefix (default: "/api/fs"). */
  apiBase?: string;
  /** Server folder path to open on launch (defaults to URL `?folder=` or server default workspace). */
  folder?: string;
  wasmUrl?: string | URL;
}

export function mountWinc(options: MountWincOptions): Promise<void>;
