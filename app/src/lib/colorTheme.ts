export const colorThemes = [
  { id: "light", label: "浅色" },
  { id: "warm", label: "暖纸" },
  { id: "dark", label: "深色" },
] as const;

export type ColorTheme = typeof colorThemes[number]["id"];

const storageKey = "matrixstudy.color-theme";

export function readColorTheme(): ColorTheme {
  try {
    const stored = localStorage.getItem(storageKey);
    return colorThemes.find(({ id }) => id === stored)?.id ?? "light";
  } catch {
    return "light";
  }
}

export function applyColorTheme(theme: ColorTheme) {
  document.documentElement.dataset.theme = theme;
  try {
    localStorage.setItem(storageKey, theme);
  } catch {
    // The choice still applies for the current window if storage is unavailable.
  }
}
