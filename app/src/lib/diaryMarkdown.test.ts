import { describe, it, expect } from "vitest";
import { assetUrlFor, forDisk, forDisplay } from "./diaryMarkdown";

const ASSETS = "/Users/u/Documents/MatrixStudy-Diary/assets";

describe("forDisplay", () => {
  it("rewrites relative assets references to asset urls for the editor", () => {
    const md = "开头\n\n![](assets/a.png)\n\n![截图](assets/b.webp)";
    expect(forDisplay(md, ASSETS)).toBe(
      [
        "开头",
        "",
        `![](${ASSETS}/a.png)`,
        "",
        `![截图](${ASSETS}/b.webp)`,
      ].join("\n"),
    );
  });

  it("leaves remote and other references untouched", () => {
    const md = "![](https://example.com/x.png)\n![](/abs/y.png)";
    expect(forDisplay(md, ASSETS)).toBe(md);
  });

  it("returns the body unchanged without an assets dir", () => {
    const md = "![](assets/a.png)";
    expect(forDisplay(md, "")).toBe(md);
  });
});

describe("forDisk", () => {
  it("rewrites absolute paths back to relative assets references", () => {
    const md = `![](${ASSETS}/a.png) 文字 [链接](${ASSETS}/b.webp)`;
    expect(forDisk(md, ASSETS)).toBe("![](assets/a.png) 文字 [链接](assets/b.webp)");
  });

  it("decodes asset:// urls produced by convertFileSrc", () => {
    const url = `asset://localhost/${encodeURIComponent(
      `${ASSETS}/带 中文-a.png`,
    )}`;
    expect(forDisk(`![](${url})`, ASSETS)).toBe("![](assets/带 中文-a.png)");
  });

  it("leaves foreign asset urls and remote images untouched", () => {
    const other = `asset://localhost/${encodeURIComponent("/Users/u/other/a.png")}`;
    const md = `![](${other})\n![](https://example.com/x.png)`;
    expect(forDisk(md, ASSETS)).toBe(md);
  });

  it("round-trips through forDisplay", () => {
    const original = "日记\n\n![](assets/a.png)\n\n![b](assets/b.webp)";
    expect(forDisk(forDisplay(original, ASSETS), ASSETS)).toBe(original);
  });
});

describe("assetUrlFor", () => {
  it("joins a relative assets reference against the assets dir", () => {
    expect(assetUrlFor("assets/2026-12-21-a.png", ASSETS)).toBe(
      `${ASSETS}/2026-12-21-a.png`,
    );
  });

  it("returns an empty string without an assets dir", () => {
    expect(assetUrlFor("assets/a.png", "")).toBe("");
  });
});
