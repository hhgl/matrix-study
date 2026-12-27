import { describe, it, expect } from "vitest";
import { formatRelativeTime, remoteStudioItemMeta, remoteStudioMeta } from "./notebookStudio";

describe("remoteStudioMeta", () => {
  it("maps NotebookLM artifact types to Chinese labels and icons", () => {
    expect(remoteStudioMeta("slide_deck")).toEqual({ label: "演示文稿", icon: "📊" });
    expect(remoteStudioMeta("mind_map")).toEqual({ label: "思维导图", icon: "🧠" });
    expect(remoteStudioMeta("interactive_report").label).toBe("交互式报告");
    expect(remoteStudioMeta("report").label).toBe("报告");
  });

  it("falls back for unknown or missing kinds", () => {
    expect(remoteStudioMeta("mystery")).toEqual({ label: "mystery", icon: "📄" });
    expect(remoteStudioMeta(null)).toEqual({ label: "产出物", icon: "📄" });
  });
});

describe("formatRelativeTime", () => {
  const now = Date.parse("2026-12-27T12:00:00Z");
  it("formats recent timestamps in minutes and hours", () => {
    expect(formatRelativeTime("2026-12-27T11:59:40Z", now)).toBe("刚刚");
    expect(formatRelativeTime("2026-12-27T11:45:00Z", now)).toBe("15 分钟前");
    expect(formatRelativeTime("2026-12-27T08:00:00Z", now)).toBe("4 小时前");
  });

  it("keeps days up to a year, then uses years", () => {
    expect(formatRelativeTime("2026-12-06T12:00:00Z", now)).toBe("21 天前");
    expect(formatRelativeTime("2026-10-29T12:00:00Z", now)).toBe("59 天前");
    expect(formatRelativeTime("2025-12-25T12:00:00Z", now)).toBe("1 年前");
  });

  it("clamps future timestamps and ignores invalid input", () => {
    expect(formatRelativeTime("2026-12-28T12:00:00Z", now)).toBe("刚刚");
    expect(formatRelativeTime(null, now)).toBe("");
    expect(formatRelativeTime("not a date", now)).toBe("");
  });
});

describe("remoteStudioItemMeta", () => {
  const now = Date.parse("2026-12-27T12:00:00Z");
  it("joins source count and relative time", () => {
    expect(remoteStudioItemMeta({ sourceCount: 51, createdAt: "2026-12-27T08:00:00Z" }, now))
      .toBe("51 个来源 · 4 小时前");
  });

  it("omits the source part when unknown and appends generation status", () => {
    expect(remoteStudioItemMeta({ sourceCount: 0, createdAt: null, status: "completed" }, now)).toBe("");
    expect(remoteStudioItemMeta({ sourceCount: 0, createdAt: "2026-12-27T11:00:00Z", status: "in_progress" }, now))
      .toBe("1 小时前 · 生成中");
    expect(remoteStudioItemMeta({ sourceCount: 2, createdAt: "2026-12-20T12:00:00Z", status: "failed" }, now))
      .toBe("2 个来源 · 7 天前 · 生成失败");
  });
});
