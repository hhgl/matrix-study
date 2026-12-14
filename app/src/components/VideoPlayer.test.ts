import { describe, it, expect, vi, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import VideoPlayer from "./VideoPlayer.vue";

beforeEach(() => {
  // jsdom/happy-dom don't implement real media playback; stub play/pause.
  vi.stubGlobal(
    "HTMLMediaElement",
    class {
      play() {
        return Promise.resolve();
      }
      pause() {}
    },
  );
});

describe("VideoPlayer", () => {
  it("binds the src to the video element", () => {
    const wrapper = mount(VideoPlayer, {
      props: { src: "asset://p03.mp4", currentTime: 0, playing: false },
    });
    const video = wrapper.find("video").element as HTMLVideoElement;
    expect(video.getAttribute("src")).toBe("asset://p03.mp4");
    expect(video.getAttribute("crossorigin")).toBe("anonymous");
  });

  it("loads an online video without requiring the publisher to allow canvas access", () => {
    const src = "https://see.stanford.edu/videos/courses/see/EE261/EE261-lecture01.mp4";
    const wrapper = mount(VideoPlayer, { props: { src, currentTime: 0, playing: false } });
    expect(wrapper.get("video").attributes("crossorigin")).toBeUndefined();
  });

  it("seeks the video when the currentTime prop changes externally", async () => {
    const wrapper = mount(VideoPlayer, {
      props: { src: "asset://p03.mp4", currentTime: 0, playing: false },
    });
    const video = wrapper.find("video").element as HTMLVideoElement;
    Object.defineProperty(video, "currentTime", {
      configurable: true,
      writable: true,
      value: 0,
    });
    await wrapper.setProps({ currentTime: 120 });
    await wrapper.vm.$nextTick();
    // a small tolerance is used for seek dedupe
    expect(video.currentTime).toBeGreaterThanOrEqual(119);
  });

  it("emits timeupdate from the video's timeupdate event", () => {
    const wrapper = mount(VideoPlayer, {
      props: { src: "asset://p03.mp4", currentTime: 0, playing: false },
    });
    const video = wrapper.find("video");
    Object.defineProperty(video.element, "currentTime", {
      configurable: true,
      value: 42.5,
    });
    video.element.dispatchEvent(new Event("timeupdate"));
    expect(wrapper.emitted("timeupdate")?.[0]).toEqual([42.5]);
  });

  // Regression: when the parent changes src and currentTime in the same tick
  // (the typical jump-to-section flow), the new <video> element is created
  // with currentTime=0 and metadata may not be loaded yet when the watcher
  // fires. We must still end up at the requested time once metadata loads.
  it("seeks to the requested time after metadata loads on src switch", async () => {
    const wrapper = mount(VideoPlayer, {
      props: { src: "asset://p03.mp4", currentTime: 0, playing: false },
    });
    // Simulate the user clicking a section in a different episode. The parent
    // bumps src + sets currentTime in one tick. We render that here by
    // changing both props together and then firing loadedmetadata — the order
    // matches the Vue runtime: new element mounted, watcher observes currentTime.
    await wrapper.setProps({ src: "asset://p05.mp4", currentTime: 7866.3 });
    await wrapper.vm.$nextTick();
    const video = wrapper.find("video").element as HTMLVideoElement;
    Object.defineProperty(video, "currentTime", {
      configurable: true,
      writable: true,
      value: 0,
    });
    // Setting currentTime on an element without metadata is a no-op in real
    // browsers. Simulate that by leaving the value at 0, then fire metadata.
    video.dispatchEvent(new Event("loadedmetadata"));
    await wrapper.vm.$nextTick();
    expect(video.currentTime).toBeGreaterThanOrEqual(7865.5);
  });
});
