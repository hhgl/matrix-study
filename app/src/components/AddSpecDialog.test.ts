import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import AddSpecDialog from "./AddSpecDialog.vue";
import type { Course, SpecVersion } from "../api";

const COURSE: Course = {
  id: "spec-1",
  title: "TS 38.331 NR RRC",
  instructor: "",
  path: "/specs/38331",
  dataDir: null,
  transcriptDir: null,
  pageOffset: 0,
  kind: "spec",
};

function version(code: string, v: string, frozen = true): SpecVersion {
  return { code, version: v, date: "2020-07", size: "4.2 MB", release: 16, frozen };
}
const V16 = version("c16", "16.0.0");
const V17 = version("c17", "17.0.0", false);

const PREVIEW = {
  meta: {
    number: "38.331",
    title: "NR; Radio Resource Control (RRC) protocol specification",
    release: 16,
    url: "https://www.3gpp.org/ftp/Specs/archive/38_series/38.331/",
  },
  recommended: V16,
  versions: [V17, V16],
};

const probeSpec = vi.fn();
const importSpec = vi.fn();
const onSpecProgress = vi.fn();

vi.mock("../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../api")>();
  return {
    ...actual,
    probeSpec: (...a: unknown[]) => probeSpec(...a),
    importSpec: (...a: unknown[]) => importSpec(...a),
    onSpecProgress: (...a: unknown[]) => onSpecProgress(...a),
  };
});

beforeEach(() => {
  probeSpec.mockReset().mockResolvedValue(PREVIEW);
  importSpec.mockReset().mockResolvedValue(COURSE);
  onSpecProgress.mockReset().mockResolvedValue(() => {});
});

function mountDialog(visible = true) {
  return mount(AddSpecDialog, { props: { visible } });
}

describe("AddSpecDialog", () => {
  it("renders nothing when hidden", () => {
    expect(mountDialog(false).find("[data-add-spec-dialog]").exists()).toBe(false);
  });

  it("shows only the spec form: no course or paper fields", () => {
    const w = mountDialog();
    expect(w.find("h2").text()).toBe("添加协议");
    expect(w.find('[role="dialog"]').attributes("aria-label")).toBe("添加协议");
    expect(w.find('[data-role="spec-number"]').exists()).toBe(true);
    expect(w.findAll('[data-action="pick-spec"]').length).toBeGreaterThan(5);
    expect(w.find('[data-role="bilibili-url"]').exists()).toBe(false);
    expect(w.find('[data-role="paper-input"]').exists()).toBe(false);
    expect(w.find('[data-role="preview-empty"]').exists()).toBe(true);
  });

  it("defaults to Rel-16", () => {
    const w = mountDialog();
    const select = w.find('[data-role="spec-release"]');
    expect((select.element as HTMLSelectElement).value).toBe("16");
  });

  it("probes a typed spec number and lists versions with the recommended one first", async () => {
    const w = mountDialog();
    await w.find("[data-role='spec-number']").setValue("38.331");
    await w.find("[data-action='spec-probe']").trigger("click");
    await flushPromises();

    expect(probeSpec).toHaveBeenCalledWith("38.331", 16);
    expect(w.find('[data-role="preview-empty"]').exists()).toBe(false);
    expect(w.find('[data-role="spec-status"]').text()).toContain("推荐 16.0.0");
    const codes = w.findAll("[data-action='choose-version']").map((b) => b.attributes("data-version"));
    expect(codes).toEqual(["c16", "c17"]);
  });

  it("picks a common spec from the list", async () => {
    const w = mountDialog();
    await w.find('[data-spec="38.323"] [data-action="pick-spec"]').trigger("click");
    await flushPromises();
    expect(probeSpec).toHaveBeenCalledWith("38.323", 16);
    expect(w.find('[data-spec="38.323"]').classes()).toContain("selected");
    expect(w.find('[data-role="preview-empty"]').exists()).toBe(false);
  });

  it("probes another release and keeps a version chosen in that release", async () => {
    const w = mountDialog();
    await w.find("[data-spec='38.331'] [data-action='pick-spec']").trigger("click");
    await flushPromises();
    await w.find("[data-version='c17']").trigger("click");
    expect(w.find("[data-version='c17']").classes()).toContain("active");

    await w.find("[data-role='spec-release']").setValue("17");
    await flushPromises();
    expect(probeSpec).toHaveBeenLastCalledWith("38.331", 17);
    // the fake archive still reports rel-16 data, so the explicit rel-16 choice is dropped
    expect(w.find("[data-version='c17']").classes()).not.toContain("active");
  });

  it("imports the active version and emits the course", async () => {
    const w = mountDialog();
    await w.find("[data-spec='38.331'] [data-action='pick-spec']").trigger("click");
    await flushPromises();
    await w.find("[data-action='import-spec']").trigger("click");
    await flushPromises();
    expect(importSpec).toHaveBeenCalledWith("38.331", 16, undefined);
    expect(w.emitted("imported")?.[0]).toEqual([COURSE]);
  });

  it("imports an explicitly chosen version", async () => {
    const w = mountDialog();
    await w.find("[data-spec='38.331'] [data-action='pick-spec']").trigger("click");
    await flushPromises();
    await w.find("[data-version='c17']").trigger("click");
    await w.find("[data-action='import-spec']").trigger("click");
    await flushPromises();
    expect(importSpec).toHaveBeenCalledWith("38.331", 16, "c17");
  });

  it("shows the backend error when probing fails", async () => {
    probeSpec.mockRejectedValue(new Error("3GPP 没有这个规范号"));
    const w = mountDialog();
    await w.find("[data-role='spec-number']").setValue("99.999");
    await w.find("[data-action='spec-probe']").trigger("click");
    await flushPromises();
    expect(w.find("[data-role='spec-error']").text()).toContain("没有这个规范号");
  });

  it("emits close from the ✕ and from the backdrop", async () => {
    const w = mountDialog();
    await w.find('[data-action="close-add-spec"]').trigger("click");
    await w.find("[data-add-spec-dialog]").trigger("click");
    expect(w.emitted("close")).toHaveLength(2);
  });
});
