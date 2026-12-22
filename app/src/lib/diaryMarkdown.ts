// Markdown <-> editor mapping for diary bodies.
//
// On disk a diary entry keeps **relative** `assets/…` references so the file
// stays readable (and movable) in Quiet/Obsidian. Inside the Milkdown editor
// those same images must load from the Tauri asset protocol, so references
// are rewritten to absolute paths before they enter the editor and rewritten
// back before the markdown is persisted.

/// Rewrites `](assets/x)` into `](<assetsDir>/x)` for display in the editor.
/// Remote and other absolute references are left alone; without an assets
/// dir the body is returned unchanged.
export function forDisplay(markdown: string, assetsDir: string): string {
  if (!assetsDir) return markdown;
  return markdown.replace(/(\]\()(assets\/[^)\s]+)(\))/g, (_m, open: string, rel: string, close: string) => {
    return `${open}${assetsDir}/${rel.slice("assets/".length)}${close}`;
  });
}

/// Rewrites editor-produced references back to relative `assets/…` form:
/// absolute paths under the assets dir and `asset://localhost/<encoded>`
/// urls from `convertFileSrc` are both normalised.
export function forDisk(markdown: string, assetsDir: string): string {
  let result = markdown;
  if (assetsDir) {
    result = result.split(`](${assetsDir}/`).join("](assets/");
    result = result.replace(
      /(\]\(asset:\/\/localhost\/)([^)\s]+)(\))/g,
      (_m, _open: string, encoded: string) => {
        try {
          const path = decodeURIComponent(encoded);
          if (path.startsWith(`${assetsDir}/`)) {
            return `](assets/${path.slice(assetsDir.length + 1)})`;
          }
        } catch {
          // not percent-encoded — leave it alone
        }
        return _m;
      },
    );
  }
  return result;
}

/// Absolute filesystem path for a relative `assets/…` reference, for the
/// asset-protocol url. Empty when no assets dir is known yet.
export function assetUrlFor(relativePath: string, assetsDir: string): string {
  if (!assetsDir) return "";
  const rest = relativePath.startsWith("assets/")
    ? relativePath.slice("assets/".length)
    : relativePath;
  return `${assetsDir}/${rest}`;
}
