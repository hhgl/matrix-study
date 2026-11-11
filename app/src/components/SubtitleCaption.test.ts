import { describe, it, expect } from "vitest";
import { mount } from "@vue/test-utils";
import SubtitleCaption from "./SubtitleCaption.vue";

const lines = [
  { start: 0, end: 5, text: "矩阵的满秩分解" },
  { start: 5, end: 10, text: "若当标准形的由来" },
];

function mountAt(time: number, visible = true) {
  return mount(SubtitleCaption, { props: { lines, time, visible } });
}

describe("SubtitleCaption", () => {
  it("shows the line that is playing", () => {
    const w = mountAt(1);
    expect(w.find("[data-role='subtitle-cur']").text()).toBe("矩阵的满秩分解");
  });

  it("shows the previous line dimmed above the current one", () => {
    const w = mountAt(6);
    expect(w.find("[data-role='subtitle-cur']").text()).toBe("若当标准形的由来");
    expect(w.find("[data-role='subtitle-prev']").text()).toBe("矩阵的满秩分解");
  });

  it("renders nothing when subtitles are switched off", () => {
    const w = mountAt(1, false);
    expect(w.find("[data-role='subtitle-caption']").exists()).toBe(false);
  });

  it("renders nothing during silence", () => {
    const w = mountAt(30);
    expect(w.find("[data-role='subtitle-caption']").exists()).toBe(false);
  });
});
