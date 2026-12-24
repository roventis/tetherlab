export interface BundledFont {
  family: "Space Grotesk" | "Plus Jakarta Sans" | "JetBrains Mono";
  weight: 400 | 500 | 600 | 700;
  cssVariable: "--font-space-grotesk" | "--font-plus-jakarta-sans" | "--font-jetbrains-mono";
  fileName: string;
  url: string;
}

const fontUrl = (fileName: string) =>
  new URL(
    `../../../../packages/design-system/assets/fonts/${fileName}`,
    import.meta.url,
  ).href;

export const BUNDLED_FONTS: readonly BundledFont[] = [
  { family: "Space Grotesk", weight: 600, cssVariable: "--font-space-grotesk", fileName: "space-grotesk-latin-600-normal.woff2", url: fontUrl("space-grotesk-latin-600-normal.woff2") },
  { family: "Space Grotesk", weight: 700, cssVariable: "--font-space-grotesk", fileName: "space-grotesk-latin-700-normal.woff2", url: fontUrl("space-grotesk-latin-700-normal.woff2") },
  { family: "Plus Jakarta Sans", weight: 400, cssVariable: "--font-plus-jakarta-sans", fileName: "plus-jakarta-sans-latin-400-normal.woff2", url: fontUrl("plus-jakarta-sans-latin-400-normal.woff2") },
  { family: "Plus Jakarta Sans", weight: 500, cssVariable: "--font-plus-jakarta-sans", fileName: "plus-jakarta-sans-latin-500-normal.woff2", url: fontUrl("plus-jakarta-sans-latin-500-normal.woff2") },
  { family: "Plus Jakarta Sans", weight: 600, cssVariable: "--font-plus-jakarta-sans", fileName: "plus-jakarta-sans-latin-600-normal.woff2", url: fontUrl("plus-jakarta-sans-latin-600-normal.woff2") },
  { family: "JetBrains Mono", weight: 600, cssVariable: "--font-jetbrains-mono", fileName: "jetbrains-mono-latin-600-normal.woff2", url: fontUrl("jetbrains-mono-latin-600-normal.woff2") },
];

export function resolvePackagedAsset(assetPath: string, baseUrl: string): string {
  if (/^[a-z][a-z0-9+.-]*:/i.test(assetPath) || assetPath.startsWith("//")) {
    throw new Error("Packaged assets must be local relative paths");
  }
  const clean = assetPath.replace(/^\.?\//, "");
  if (clean.split("/").includes("..")) {
    throw new Error("Packaged asset path must not traverse directories");
  }
  return new URL(clean, baseUrl).href;
}

export interface FontLoadResult extends BundledFont {
  status: "loaded" | "missing" | "error";
}

export async function verifyBundledFonts(
  fontSet: FontFaceSet = document.fonts,
): Promise<FontLoadResult[]> {
  return Promise.all(
    BUNDLED_FONTS.map(async (font) => {
      try {
        const loaded = await fontSet.load(`${font.weight} 16px "${font.family}"`);
        return { ...font, status: loaded.length ? "loaded" as const : "missing" as const };
      } catch {
        return { ...font, status: "error" as const };
      }
    }),
  );
}
