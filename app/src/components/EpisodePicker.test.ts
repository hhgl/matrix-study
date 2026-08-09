import { describe, it, expect, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { setActivePinia, createPinia } from "pinia";
import EpisodePicker from "./EpisodePicker.vue";
import type { Index, SectionLocation } from "../lib/segmentQuery";

let pinia: ReturnType<typeof createPinia>;

beforeEach(() => {
  pinia = createPinia();
  setActivePinia(pinia);
});

// Minimal index store so the component can resolve episode titles from ids.
const index = {
  textbook: {
    title: "t",
    author: "a",
    pdfFile: "x.pdf",
    pageOffset: 10,
  },
  chapters: [],
  episodes: [
    {
      id: "p02",
      title: "第0章-复习与引申、第1章-线性空间和线性变换",
      videoFile: "p02.mp4",
      transcriptFile: "t.json",
      durationSec: 9220,
      segments: [],
    },
    {
      id: "p03",
      title: "第1章续-内积空间",
      videoFile: "p03.mp4",
      transcriptFile: "t.json",
      durationSec: 5000,
      segments: [],
    },
  ],
} as unknown as Index;

const options: SectionLocation[] = [
  { episodeId: "p02", videoStart: 120, pdfPage: 25 },
  { episodeId: "p03", videoStart: 3661, pdfPage: 40 },
];

function mountPicker() {
  return mount(EpisodePicker, {
    props: { sectionNumber: "1.1", sectionTitle: "线性空间", index, options },
  });
}

describe("EpisodePicker", () => {
  it("renders one button per episode entry showing title and timestamp", () => {
    const wrapper = mountPicker();
    const buttons = wrapper.findAll("[data-role='episode-entry']");
    expect(buttons).toHaveLength(2);
    expect(buttons[0].text()).toContain("第0章-复习与引申");
    expect(buttons[0].text()).toContain("02:00");
    expect(buttons[1].text()).toContain("1:01:01");
  });

  it("emits choose with the selected location when an entry is clicked", async () => {
    const wrapper = mountPicker();
    await wrapper.findAll("[data-role='episode-entry']")[1].trigger("click");
    const emitted = wrapper.emitted("choose");
    expect(emitted).toBeTruthy();
    expect(emitted![0]).toEqual([options[1]]);
  });

  it("emits cancel and exposes a cancel control", async () => {
    const wrapper = mountPicker();
    await wrapper.find("[data-role='cancel']").trigger("click");
    expect(wrapper.emitted("cancel")).toBeTruthy();
  });

  it("renders nothing when there are no options", () => {
    const wrapper = mount(EpisodePicker, {
      props: { sectionNumber: "9.9", sectionTitle: "x", index, options: [] },
    });
    expect(wrapper.find("[data-role='picker']").exists()).toBe(false);
  });

  it("falls back to the episode id when an episode is not found", () => {
    const wrapper = mount(EpisodePicker, {
      props: {
        sectionNumber: "1.1",
        sectionTitle: "x",
        index,
        options: [{ episodeId: "p99", videoStart: 0, pdfPage: 1 }],
      },
    });
    expect(wrapper.find("[data-role='episode-entry']").text()).toContain("p99");
  });
});
