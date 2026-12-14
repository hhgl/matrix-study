import { flushPromises, mount } from "@vue/test-utils";
import { expect, it, vi } from "vitest";
import PaperNotebooks from "./PaperNotebooks.vue";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

it("keeps a source and page-linked note after closing and reopening", async () => {
  localStorage.clear();
  const legacy = { id: "legacy", title: "旧专题", question: "", sources: [], notes: [] };
  const key = "matrixstudy.paper-notebooks.v1";
  localStorage.setItem(key, JSON.stringify([legacy]));
  const stored = new Map<string, unknown>();
  invoke.mockImplementation(async (command, { legacy, notebook }) => {
    if (command === "load_paper_notebooks") {
      for (const item of legacy) if (!stored.has(item.id)) stored.set(item.id, item);
      return [...stored.values()];
    }
    stored.set(notebook.id, JSON.parse(JSON.stringify(notebook)));
  });
  const props = {
    courses: [{ id: "a", kind: "paper", title: "Paper A", instructor: "", path: "", pageOffset: 0 }],
    currentSource: "a",
    currentPage: 4,
  };
  const first = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  expect(first.get("nav").text()).toContain("旧专题");
  expect(localStorage.getItem(key)).toBeNull();
  await first.get('input[aria-label="新专题名称"]').setValue("专题 A");
  await first.get("form").trigger("submit");
  await flushPromises();
  await first.get('input[type="checkbox"]').setValue(true);
  await flushPromises();
  await first.findAll("textarea")[1].setValue("实验条件");
  await first.findAll("form")[2].trigger("submit");
  await flushPromises();
  first.unmount();

  const reopened = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await reopened.findAll("nav button")[1].trigger("click");

  expect(reopened.get("article").text()).toContain("实验条件");
  await reopened.get("article button").trigger("click");
  expect(reopened.emitted("open-source")).toEqual([["a", 4]]);
  reopened.unmount();
  localStorage.clear();
});
