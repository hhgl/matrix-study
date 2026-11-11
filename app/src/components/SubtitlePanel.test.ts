import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import SubtitlePanel from "./SubtitlePanel.vue";

const lines = [
  { start: 0, end: 4, text: "第一句" },
  { start: 4, end: 8, text: "第二句" },
  { start: 8, end: 12, text: "第三句" },
  { start: 12, end: 16, text: "第四句" },
  { start: 16, end: 20, text: "第五句" },
  { start: 20, end: 24, text: "第六句" },
  { start: 24, end: 28, text: "第七句" },
  { start: 28, end: 32, text: "第八句" },
];

function mountAt(time: number, visible = true) {
  return mount(SubtitlePanel, { props: { lines, time, visible } });
}

describe("SubtitlePanel", () => {
  it("renders nothing when subtitles are off", () => {
    const w = mountAt(5, false);
    expect(w.find("[data-role='subtitle-panel']").exists()).toBe(false);
  });

  it("highlights the line that is playing", () => {
    const w = mountAt(9);
    const active = w.find("[data-active='true']");
    expect(active.exists()).toBe(true);
    expect(active.text()).toContain("第三句");
    expect(w.findAll(".line.current")).toHaveLength(1);
  });

  it("shows surrounding lines and their timestamps", () => {
    const w = mountAt(9);
    const all = w.findAll(".line");
    expect(all.length).toBeGreaterThan(1);
    expect(all.map((l) => l.text()).join("|")).toContain("第二句");
    expect(all.map((l) => l.text()).join("|")).toContain("第四句");
    expect(all[0].text()).toMatch(/\d{2}:\d{2}/);
  });

  it("emits seek with the clicked line start", async () => {
    const w = mountAt(9);
    const target = w.findAll(".line").find((l) => l.text().includes("第五句"))!;
    await target.trigger("click");
    expect(w.emitted("seek")![0][0]).toBe(16);
  });

  it("falls back gracefully with no lines", () => {
    const w = mount(SubtitlePanel, { props: { lines: [], time: 3, visible: true } });
    expect(w.text()).toContain("还没有字幕");
  });
});
