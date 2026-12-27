import { flushPromises, mount } from "@vue/test-utils";
import { expect, it, vi } from "vitest";
import PaperNotebooks from "./PaperNotebooks.vue";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function makeStore(seed: unknown[]) {
  const stored = new Map<string, unknown>();
  for (const item of seed) stored.set((item as { id: string }).id, item);
  invoke.mockImplementation(async (command: string, args: Record<string, unknown>) => {
    if (command === "load_paper_notebooks") return [...stored.values()];
    if (command === "save_paper_notebook") {
      const notebook = JSON.parse(JSON.stringify(args.notebook));
      stored.set(notebook.id, notebook);
      return;
    }
    if (command === "delete_paper_notebook") {
      stored.delete(args.id as string);
      return;
    }
    throw new Error(`unexpected command ${command}`);
  });
  return stored;
}

const props = {
  courses: [{ id: "a", kind: "paper", title: "Paper A", instructor: "", path: "", pageOffset: 0 }],
  currentSource: "a",
  currentPage: 4,
};

async function openDetail(wrapper: ReturnType<typeof mount>, index = 0) {
  const card = wrapper.findAll("article.notebook-card")[index];
  await card.get(".card-menu > button").trigger("click");
  const manage = card.get(".card-menu-pop").findAll("button").find(b => b.text() === "管理文献");
  expect(manage).toBeTruthy();
  await manage!.trigger("click");
  await flushPromises();
}

it("keeps the library brief after closing and reopening", async () => {
  localStorage.clear();
  const legacy = { id: "legacy", title: "旧专题", question: "", sources: ["a"], notes: [] };
  makeStore([legacy]);
  const first = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  // Landing grid shows the notebook card first; the card's menu opens the detail.
  expect(first.get("main").text()).toContain("旧专题");
  await openDetail(first);
  expect(first.get("section.document-shelf").text()).toContain("Paper A");
  // 文献库说明 round-trips through save_paper_notebook.
  await first.get("#brief-input").setValue("无线电地图与信道估计相关文献");
  await first.get("section.library-brief form").trigger("submit");
  await flushPromises();
  const saved = invoke.mock.calls.filter(([command]) => command === "save_paper_notebook").slice(-1)[0];
  expect((saved![1].notebook as { question: string }).question).toBe("无线电地图与信道估计相关文献");
  first.unmount();

  const reopened = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await openDetail(reopened);
  await flushPromises();

  expect((reopened.get("#brief-input").element as HTMLTextAreaElement).value).toContain("无线电地图");
  reopened.unmount();
  localStorage.clear();
});

it("enters the research assistant when double-clicking a card with sources", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "波束空间论文", question: "", sources: ["a"], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card button.card-open").trigger("dblclick");
  expect(wrapper.emitted("research")).toEqual([[["a"], "n1"]]);
  expect(wrapper.find("section.document-shelf").exists()).toBe(false);
  wrapper.unmount();
  localStorage.clear();
});

it("single click opens the detail and never research, even on cards with sources", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "波束空间论文", question: "", sources: ["a"], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card button.card-open").trigger("click");
  await new Promise(resolve => setTimeout(resolve, 300));
  expect(wrapper.emitted("research")).toBeUndefined();
  expect(wrapper.get("main").text()).toContain("文献库说明");
  wrapper.unmount();
  localStorage.clear();
});

it("a double click suppresses the pending single-click detail open", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "波束空间论文", question: "", sources: ["a"], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card button.card-open").trigger("dblclick");
  await new Promise(resolve => setTimeout(resolve, 300));
  expect(wrapper.emitted("research")).toEqual([[["a"], "n1"]]);
  wrapper.unmount();
  localStorage.clear();
});

it("opens research from the card body but not from its menu", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "波束空间论文", question: "", sources: ["a"], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card .card-menu > button").trigger("click");
  expect(wrapper.emitted("research")).toBeUndefined();
  await wrapper.get("article.notebook-card button.card-open").trigger("dblclick");
  expect(wrapper.emitted("research")).toEqual([[["a"], "n1"]]);
  wrapper.unmount();
  localStorage.clear();
});

it("opens the detail when clicking a card without sources", async () => {
  localStorage.clear();
  makeStore([{ id: "n2", title: "空专题", question: "", sources: [], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card button.card-open").trigger("click");
  await new Promise(resolve => setTimeout(resolve, 300));
  await flushPromises();
  expect(wrapper.emitted("research")).toBeUndefined();
  expect(wrapper.get("main").text()).toContain("文献库说明");
  wrapper.unmount();
  localStorage.clear();
});

it("renders the landing grid with emoji, date and source count", async () => {
  localStorage.clear();
  makeStore([
    { id: "n1", title: "波束空间论文", question: "", sources: ["a"], notes: [], emoji: "📡", updatedAt: new Date("2026-12-14T08:00:00").getTime() },
    { id: "n2", title: "无线电地图", question: "", sources: [], notes: [] },
  ]);
  const wrapper = mount(PaperNotebooks, { props: { ...props, currentSource: "" }, attachTo: document.body });
  await flushPromises();
  const cards = wrapper.findAll("article.notebook-card");
  expect(cards).toHaveLength(2);
  expect(cards[0].text()).toContain("波束空间论文");
  expect(cards[0].text()).toContain("📡");
  expect(cards[0].text()).toMatch(/2026年12月14日/);
  expect(cards[0].text()).toContain("1 个来源");
  // Legacy card without emoji/updatedAt still renders with fallbacks.
  expect(cards[1].text()).toContain("—");
  wrapper.unmount();
  localStorage.clear();
});

it("filters notebooks by search query", async () => {
  localStorage.clear();
  makeStore([
    { id: "n1", title: "波束空间论文", question: "", sources: [], notes: [] },
    { id: "n2", title: "无线电地图", question: "", sources: [], notes: [] },
  ]);
  const wrapper = mount(PaperNotebooks, { props: { ...props, currentSource: "" }, attachTo: document.body });
  await flushPromises();
  await wrapper.get('input[aria-label="搜索专题"]').setValue("波束");
  await flushPromises();
  const cards = wrapper.findAll("article.notebook-card");
  expect(cards).toHaveLength(1);
  expect(cards[0].text()).toContain("波束空间论文");
  wrapper.unmount();
  localStorage.clear();
});

it("creates a notebook from the header form and opens its detail", async () => {
  localStorage.clear();
  makeStore([]);
  const wrapper = mount(PaperNotebooks, { props: { ...props, currentSource: "" }, attachTo: document.body });
  await flushPromises();
  await wrapper.get('input[aria-label="新专题名称"]').setValue("智能体架构");
  await wrapper.get("header form").trigger("submit");
  await flushPromises();
  expect(wrapper.get("main").text()).toContain("文献库说明");
  const saved = invoke.mock.calls.filter(([command]) => command === "save_paper_notebook").slice(-1)[0];
  expect(saved).toBeTruthy();
  const notebook = saved![1].notebook as { title: string; emoji: string; updatedAt: number };
  expect(notebook.title).toBe("智能体架构");
  expect(notebook.emoji).toBeTruthy();
  expect(notebook.updatedAt).toBeGreaterThan(0);
  wrapper.unmount();
  localStorage.clear();
});

it("renames a notebook from the card menu", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "旧名", question: "", sources: [], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props: { ...props, currentSource: "" }, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card .card-menu > button").trigger("click");
  await wrapper.get("article.notebook-card .card-menu-pop button").trigger("click");
  const input = wrapper.get('article.notebook-card input[aria-label="专题名称"]');
  await input.setValue("新名");
  await input.element.closest("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await flushPromises();
  expect(wrapper.get("article.notebook-card").text()).toContain("新名");
  const saved = invoke.mock.calls.filter(([command]) => command === "save_paper_notebook").slice(-1)[0];
  expect((saved![1].notebook as { title: string }).title).toBe("新名");
  wrapper.unmount();
  localStorage.clear();
});

it("cancels rename on Escape without saving", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "原名", question: "", sources: [], notes: [] }]);
  const savesBefore = invoke.mock.calls.filter(([command]) => command === "save_paper_notebook").length;
  const wrapper = mount(PaperNotebooks, { props: { ...props, currentSource: "" }, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card .card-menu > button").trigger("click");
  await wrapper.get("article.notebook-card .card-menu-pop button").trigger("click");
  const input = wrapper.get('article.notebook-card input[aria-label="专题名称"]');
  await input.setValue("改名");
  await input.trigger("keydown.esc");
  await flushPromises();
  expect(wrapper.get("article.notebook-card strong").text()).toBe("原名");
  const savesAfter = invoke.mock.calls.filter(([command]) => command === "save_paper_notebook").length;
  expect(savesAfter).toBe(savesBefore);
  wrapper.unmount();
  localStorage.clear();
});

it("deletes a notebook after confirmation", async () => {
  localStorage.clear();
  makeStore([{ id: "n1", title: "待删专题", question: "", sources: [], notes: [] }]);
  const wrapper = mount(PaperNotebooks, { props: { ...props, currentSource: "" }, attachTo: document.body });
  await flushPromises();
  await wrapper.get("article.notebook-card .card-menu > button").trigger("click");
  const pop = () => wrapper.get("article.notebook-card .card-menu-pop");
  await pop().findAll("button").find(b => b.text() === "删除")!.trigger("click");
  expect(pop().text()).toContain("确认删除");
  await pop().findAll("button").find(b => b.text() === "确认删除？")!.trigger("click");
  await flushPromises();
  expect(wrapper.findAll("article.notebook-card")).toHaveLength(0);
  expect(invoke.mock.calls.some(([command, args]) =>
    command === "delete_paper_notebook" && args.id === "n1")).toBe(true);
  wrapper.unmount();
  localStorage.clear();
});

it("NotebookLM tab lists remote notebooks and clicking one emits remote-notebook", async () => {
  localStorage.clear();
  makeStore([]);
  invoke.mockImplementation(async (command: string) => {
    if (command === "load_paper_notebooks") return [];
    if (command === "list_notebooklm_notebooks") {
      return [{ id: "824babdc1", title: "工程矩阵理论-周建华" }];
    }
    throw new Error(`unexpected command ${command}`);
  });
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  // Switch to the NotebookLM tab; the listing loads lazily.
  await wrapper.get("nav.landing-tabs button[aria-selected='false']").trigger("click");
  await flushPromises();
  expect(wrapper.get("nav.landing-tabs button[aria-selected='true']").text()).toContain("NotebookLM");
  const card = wrapper.get("article.notebook-card.remote .card-open");
  expect(card.text()).toContain("工程矩阵理论-周建华");
  await card.trigger("click");
  expect(wrapper.emitted("remote-notebook")).toEqual([["824babdc1", "工程矩阵理论-周建华"]]);
});

it("offers a NotebookLM login button in the topic library's NotebookLM tab", async () => {
  localStorage.clear();
  makeStore([]);
  let loggedIn = false;
  invoke.mockImplementation(async (command: string) => {
    if (command === "load_paper_notebooks") return [];
    if (command === "list_notebooklm_notebooks") {
      if (!loggedIn) throw new Error("NotebookLM 登录会话已失效，请重新登录。");
      return [{ id: "824babdc1", title: "波束空间论文" }];
    }
    if (command === "login_notebooklm") {
      loggedIn = true;
      return;
    }
    throw new Error(`unexpected command ${command}`);
  });
  const wrapper = mount(PaperNotebooks, { props, attachTo: document.body });
  await flushPromises();
  await wrapper.get("nav.landing-tabs button[aria-selected='false']").trigger("click");
  await flushPromises();
  expect(wrapper.get('[data-role="login-notebooklm"]').text()).toContain("登录 NotebookLM");
  await wrapper.get('[data-role="login-notebooklm"]').trigger("click");
  await flushPromises();
  expect(invoke.mock.calls.some(([command]) => command === "login_notebooklm")).toBe(true);
  expect(wrapper.get("article.notebook-card.remote .card-open").text()).toContain("波束空间论文");
  wrapper.unmount();
});
