import { describe, it, expect, beforeEach, vi } from "vitest";
import { mount, flushPromises } from "@vue/test-utils";
import { nextTick } from "vue";
import { setActivePinia, createPinia } from "pinia";
import ChatPanel from "./ChatPanel.vue";
import { useChatStore } from "../stores/chat";
import { useIndexStore } from "../stores/index";
import { loadLatestSession } from "../api";

// Mock the api module so the store's default backend doesn't hit Tauri.
vi.mock("../api", () => ({
  chat: vi.fn(() => Promise.resolve()),
  getTranscriptWindow: vi.fn(() => Promise.resolve("ctx")),
  onChatEvent: vi.fn(() => Promise.resolve(() => {})),
  loadLatestSession: vi.fn(() => Promise.resolve({ sessionId: null, title: "", messages: [] })),
  saveChatNote: vi.fn(() => Promise.resolve()),
  saveGeneratedImage: vi.fn((src: string) => Promise.resolve(`/tmp/saved-${src.slice(-10)} (100 bytes)`)),
}));

let pinia: ReturnType<typeof createPinia>;

function mountPanel(props: Record<string, unknown> = {}) {
  return mount(ChatPanel, {
    props,
    global: { plugins: [pinia] },
  });
}

describe("ChatPanel", () => {
  beforeEach(() => {
    pinia = createPinia();
    setActivePinia(pinia);
  });

  it("labels the panel 论文导读 for paper courses and hides the transcript toggle", () => {
    const wrapper = mountPanel({ paper: true });
    expect(wrapper.find(".chat-title").text()).toBe("论文导读");
    expect(wrapper.find(".ctx-toggle").exists()).toBe(false);
    expect(wrapper.find(".chat-hint").text()).toContain("分三阶段");
  });

  it("shows the budget chip only after a budget event and flags near-cap turns", async () => {
    const chat = useChatStore();
    const wrapper = mountPanel();
    expect(wrapper.find('[data-role="budget"]').exists()).toBe(false);
    chat.handleEvent({ type: "budget", used: 1500, inputCap: 24576, outputCap: 8192 });
    await nextTick();
    const chip = wrapper.get('[data-role="budget"]');
    expect(chip.text()).toBe("上下文 ~1.5k / 25k");
    expect(chip.attributes("data-near")).toBe("false");
    chat.handleEvent({ type: "budget", used: 22000, inputCap: 24576, outputCap: 8192 });
    await nextTick();
    expect(wrapper.get('[data-role="budget"]').attributes("data-near")).toBe("true");
    wrapper.unmount();
  });

  it("keeps the course Q&A panel for real courses", () => {
    const wrapper = mountPanel();
    expect(wrapper.find(".chat-title").text()).toBe("课程问答");
    expect(wrapper.find(".ctx-toggle").exists()).toBe(true);
  });

  it("attaches a pasted screenshot to the next message", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    const file = new File(["abc"], "shot.png", { type: "image/png" });
    const textarea = wrapper.get("textarea");
    textarea.trigger("paste", { clipboardData: { files: [file] } });
    await flushPromises();
    expect(store.pendingImages).toEqual([
      { mediaType: "image/png", dataBase64: btoa("abc") },
    ]);
    expect(wrapper.find('[data-test="pending-images"]').exists()).toBe(true);
  });

  it("keeps text pastes native in the question box", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    const textarea = wrapper.get("textarea");
    textarea.element.value = "";
    textarea.trigger("paste", { clipboardData: { files: [] } });
    await flushPromises();
    expect(store.pendingImages).toEqual([]);
    expect(wrapper.find('[data-test="pending-images"]').exists()).toBe(false);
  });

  it("uses the spec expert panel for spec reading, without course controls", () => {
    const wrapper = mountPanel({ spec: true, courseTitle: "3GPP TS 38.300" });
    expect(wrapper.find(".chat-title").text()).toBe("规范问答");
    expect(wrapper.find(".ctx-toggle").exists()).toBe(false);
    expect(wrapper.text()).toContain("规范阅读问答");
  });

  it("tracks the guided stage from the user's stage triggers", async () => {
    const wrapper = mountPanel({ paper: true });
    const store = useChatStore();
    // A fresh paper session starts at stage one.
    expect(wrapper.get('[data-role="paper-stage"]').text()).toBe("阶段1");
    store.messages.push({ role: "user", text: "这篇论文讲了什么？" });
    store.messages.push({ role: "assistant", text: "宏观解读…你可以回复「进入阶段二」继续。" });
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-role="paper-stage"]').text()).toBe("阶段1");
    store.messages.push({ role: "user", text: "进入阶段二" });
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-role="paper-stage"]').text()).toBe("阶段2");
    store.messages.push({ role: "user", text: "进入阶段三" });
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-role="paper-stage"]').text()).toBe("阶段3");
    // Assistant quotes of the trigger text must not advance the stage.
    store.messages.push({ role: "assistant", text: "现在进入阶段二" });
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-role="paper-stage"]').text()).toBe("阶段3");
    wrapper.unmount();
  });

  it("does not show the stage chip for regular courses", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.messages.push({ role: "user", text: "进入阶段三" });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-role="paper-stage"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("renders model-suggested follow-up questions as chips and sends on click", async () => {
    const wrapper = mountPanel({ paper: true });
    const store = useChatStore();
    const sendSpy = vi.spyOn(store, "send").mockResolvedValue(undefined);
    store.messages.push({
      role: "assistant",
      text: "宏观解读……\n\n> 💡 **阶段提示**：回复「进入阶段二」。\n\n【推荐问题】\n1. 展开讲讲滑动窗口注意力\n2. 训练数据是怎么选的？\n3. 和 LLaMA 的成本对比如何",
    });
    await wrapper.vm.$nextTick();
    const chips = wrapper.findAll('[data-role="followup"]');
    expect(chips.length).toBe(3);
    expect(chips[0].text()).toContain("滑动窗口注意力");
    // The raw block is stripped from the bubble body.
    expect(wrapper.get('[data-role="md-text"]').element.innerHTML).not.toContain("【推荐问题】");
    await chips[1].trigger("click");
    expect(sendSpy).toHaveBeenCalledWith("训练数据是怎么选的？");
    // Chips appearing after streaming must scroll the list to reveal them.
    // jsdom has no layout, so stub scrollHeight and assert the assignment.
    const list = wrapper.get('[data-role="messages"]').element as HTMLElement;
    Object.defineProperty(list, "scrollHeight", { value: 500, configurable: true });
    store.messages.push({
      role: "assistant",
      text: "第二答\n\n【推荐问题】\n1. 新的追问",
    });
    await wrapper.vm.$nextTick();
    await wrapper.vm.$nextTick();
    expect(list.scrollTop).toBe(500);
    wrapper.unmount();
  });

  it("hides follow-up chips for older answers and while streaming", async () => {
    const wrapper = mountPanel({ paper: true });
    const store = useChatStore();
    store.messages.push({
      role: "assistant",
      text: "第一答\n\n【推荐问题】\n1. 追问一",
    });
    await wrapper.vm.$nextTick();
    expect(wrapper.findAll('[data-role="followup"]').length).toBe(1);
    store.messages.push({ role: "user", text: "追问一" });
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-role="followups"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("exposes a configurable bold color and persists the choice", async () => {
    const wrapper = mountPanel({ paper: true });
    const root = wrapper.get(".chat-panel").element as HTMLElement;
    const DEFAULT = "#1a6fd4";
    expect(root.style.getPropertyValue("--md-strong-color")).toBe(DEFAULT);
    const picker = wrapper.get('[data-role="strong-color"]');
    expect((picker.element as HTMLInputElement).value).toBe(DEFAULT);
    await picker.setValue("#aa2222");
    expect(root.style.getPropertyValue("--md-strong-color")).toBe("#aa2222");
    expect(localStorage.getItem("matrixstudy.md-strong-color")).toBe("#aa2222");
    wrapper.unmount();
  });

  it("renders a textarea and a send button", () => {
    const wrapper = mountPanel();
    expect(wrapper.find("textarea").exists()).toBe(true);
    expect(wrapper.find("[data-action='send']").exists()).toBe(true);
  });

  it("typesets math in user bubbles too", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.messages.push({ role: "user", text: "什么是 $x^2$？还有 $\\frac{1}{2}$。" });
    await wrapper.vm.$nextTick();
    const bubble = wrapper.find('[data-role="user-text"]');
    expect(bubble.find(".katex").exists()).toBe(true);
    // KaTeX keeps the raw source in hidden MathML/annotation nodes; the
    // visible rendering must not leak TeX commands like \frac.
    expect(bubble.find(".katex .katex-html").text()).not.toContain("\\frac");
    wrapper.unmount();
  });

  it("shows attached screenshots inside the user bubble", async () => {
    const wrapper = mountPanel();
    // let mount-time session restore settle so it cannot wipe the pushes below
    await flushPromises();
    const store = useChatStore();
    store.messages.push({
      role: "user",
      text: "解释这个公式的物理意义",
      images: [{ mediaType: "image/png", dataBase64: "aGVsbG8=" }],
    });
    await wrapper.vm.$nextTick();
    const sent = wrapper.find('[data-role="sent-images"]');
    expect(sent.exists()).toBe(true);
    expect(sent.find("img").attributes("src")).toBe("data:image/png;base64,aGVsbG8=");
    // a text-only message must not render an empty attachments strip
    store.messages.push({ role: "user", text: "没有图" });
    await wrapper.vm.$nextTick();
    const strips = wrapper.findAll('[data-role="sent-images"]');
    expect(strips.length).toBe(1);
    wrapper.unmount();
  });

  it("restores saved attachments with asset URLs and opens them in the lightbox", async () => {
    vi.mocked(loadLatestSession).mockResolvedValueOnce({
      sessionId: "s-1",
      title: "会话",
      messages: [
        {
          seq: 1,
          role: "user",
          content: "解释这个公式的物理意义",
          images: [
            {
              mediaType: "image/png",
              path: "/data/attachments/s-1/shot-1.png",
              assetUrl: "asset://localhost/%2Fdata%2Fattachments%2Fs-1%2Fshot-1.png",
            },
          ],
        },
      ],
    });
    const wrapper = mountPanel();
    await flushPromises();
    const sent = wrapper.find('[data-role="sent-images"]');
    expect(sent.exists()).toBe(true);
    const img = sent.find("img");
    expect(img.attributes("src")).toBe(
      "asset://localhost/%2Fdata%2Fattachments%2Fs-1%2Fshot-1.png",
    );
    // clicking the restored attachment opens the lightbox for full size + save
    await img.trigger("click");
    expect(wrapper.find('[data-role="img-lightbox"]').exists()).toBe(true);
    wrapper.unmount();
  });

  it("can expand the input textarea and keeps the draft", async () => {
    const wrapper = mountPanel();
    const toggle = () => wrapper.find('[data-action="toggle-input-expand"]');
    const ta = () => wrapper.find("textarea");
    expect(toggle().exists()).toBe(true);
    // collapsed by default
    expect(ta().classes()).not.toContain("expanded");
    await ta().setValue("多行草稿");
    await toggle().trigger("click");
    expect(ta().classes()).toContain("expanded");
    // enlarging must not lose what was typed
    expect((ta().element as HTMLTextAreaElement).value).toBe("多行草稿");
    await toggle().trigger("click");
    expect(ta().classes()).not.toContain("expanded");
    wrapper.unmount();
  });

  it("send is disabled while empty or streaming", async () => {
    const wrapper = mountPanel();
    const send = () =>
      wrapper.find<HTMLButtonElement>("[data-action='send']").element;
    expect(send().disabled).toBe(true);

    await wrapper.find("textarea").setValue("一个问题");
    expect(send().disabled).toBe(false);
  });

  it("calls store.send with the text and clears the input on submit", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    const sendSpy = vi.spyOn(store, "send").mockResolvedValue(undefined);

    await wrapper.find("textarea").setValue("什么是秩?");
    await wrapper.find("[data-action='send']").trigger("click");

    expect(sendSpy).toHaveBeenCalledWith("什么是秩?");
    // Input cleared after sending.
    expect((wrapper.find("textarea").element as HTMLTextAreaElement).value).toBe("");
  });

  it("renders user and assistant messages from the store", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.messages.push(
      { role: "user", text: "你好" },
      { role: "assistant", text: "同学你好。" },
    );
    await wrapper.vm.$nextTick();
    const bubbles = wrapper.findAll(".bubble[data-role]");
    expect(bubbles.map((b) => b.attributes("data-role"))).toEqual([
      "user",
      "assistant",
    ]);
    expect(bubbles[1].text()).toContain("同学你好。");
  });

  it("warns when an assistant message was truncated by the output limit", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.messages.push(
      { role: "user", text: "推导" },
      { role: "assistant", text: "于是", truncated: true },
    );
    await wrapper.vm.$nextTick();
    const note = wrapper.find("[data-role='truncated']");
    expect(note.exists()).toBe(true);
    expect(note.text()).toContain("截断");
  });

  it("shows the streaming error when present", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.error = "HTTP 401";
    await wrapper.vm.$nextTick();
    expect(wrapper.find("[data-role='error']").text()).toContain("HTTP 401");
  });

  it("sends on Enter (without shift/meta)", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    const sendSpy = vi.spyOn(store, "send").mockResolvedValue(undefined);
    await wrapper.find("textarea").setValue("快捷键发送");
    await wrapper.find("textarea").trigger("keydown", { key: "Enter" });
    expect(sendSpy).toHaveBeenCalledWith("快捷键发送");
  });

  it("does not send on Shift+Enter (allows newline)", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    const sendSpy = vi.spyOn(store, "send").mockResolvedValue(undefined);
    await wrapper.find("textarea").setValue("多行");
    await wrapper
      .find("textarea")
      .trigger("keydown", { key: "Enter", shiftKey: true });
    expect(sendSpy).not.toHaveBeenCalled();
  });

  describe("pending image attachments (PDF box-select)", () => {
    it("renders one thumbnail per pending image in the store", async () => {
      const wrapper = mountPanel();
      const store = useChatStore();
      store.addPendingImage({ mediaType: "image/png", dataBase64: "AAA" });
      store.addPendingImage({ mediaType: "image/png", dataBase64: "BBB" });
      await wrapper.vm.$nextTick();
      const thumbs = wrapper.findAll("[data-test='pending-image']");
      expect(thumbs.length).toBe(2);
    });

    it("removes the image at the clicked remove button's index", async () => {
      const wrapper = mountPanel();
      const store = useChatStore();
      store.addPendingImage({ mediaType: "image/png", dataBase64: "AAA" });
      store.addPendingImage({ mediaType: "image/png", dataBase64: "BBB" });
      await wrapper.vm.$nextTick();
      const removeButtons = wrapper.findAll("[data-action='remove-pending-image']");
      await removeButtons[0].trigger("click");
      expect(store.pendingImages.map((i) => i.dataBase64)).toEqual(["BBB"]);
    });

    it("hides the pending-images row when the queue is empty", () => {
      const wrapper = mountPanel();
      expect(wrapper.find("[data-test='pending-images']").exists()).toBe(false);
    });
  });

  describe("failover toast", () => {
    beforeEach(() => {
      setActivePinia(createPinia());
    });

    it("renders the notice strip when switchNotice is set", () => {
      const chat = useChatStore();
      chat.switchNotice = "已切换至 doubao-seed-2.0-lite（doubao-seed-2.0-lite）";
      const wrapper = mount(ChatPanel, { attachTo: document.body });
      const strip = wrapper.find('[data-role="switch-notice"]');
      expect(strip.exists()).toBe(true);
      expect(strip.text()).toContain("doubao-seed-2.0-lite");
      wrapper.unmount();
    });

    it("does not render the strip when switchNotice is null", () => {
      const chat = useChatStore();
      chat.switchNotice = null;
      const wrapper = mount(ChatPanel, { attachTo: document.body });
      expect(wrapper.find('[data-role="switch-notice"]').exists()).toBe(false);
      wrapper.unmount();
    });
  });
});

describe("citation chips", () => {
  it("renders a chip per quoted passage and emits jump on click", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.messages = [
      { role: "user", text: "基是什么" },
      {
        role: "assistant",
        text: "基是极大无关组。",
        citations: [
          { episodeId: "p03", tStart: 1234, section: "1.2", pdfPage: 31, snippet: "…基…" },
        ],
      },
    ];
    await wrapper.vm.$nextTick();
    const chip = wrapper.find("[data-citation='0']");
    expect(chip.exists()).toBe(true);
    expect(chip.text()).toContain("§1.2");
    expect(chip.text()).toContain("p.31");
    await chip.trigger("click");
    expect(wrapper.emitted("jump")![0][0]).toMatchObject({ episodeId: "p03", tStart: 1234 });
  });

  it("renders no chips when the answer has no citations", async () => {
    const wrapper = mountPanel();
    const store = useChatStore();
    store.messages = [
      { role: "user", text: "q" },
      { role: "assistant", text: "a" },
    ];
    await wrapper.vm.$nextTick();
    expect(wrapper.find("[data-role='citations']").exists()).toBe(false);
  });

  it("asks the parent to toggle fullscreen", async () => {
    const wrapper = mountPanel();
    const button = wrapper.find("[data-action='toggle-chat-fullscreen']");
    expect(button.text()).toContain("全屏");
    await button.trigger("click");
    expect(wrapper.emitted("toggle-fullscreen")).toHaveLength(1);
  });

  it("labels the button as exit when already fullscreen", () => {
    const wrapper = mountPanel({ fullscreen: true });
    const button = wrapper.find("[data-action='toggle-chat-fullscreen']");
    expect(button.text()).toContain("退出全屏");
    expect(button.attributes("aria-pressed")).toBe("true");
  });
});

describe("ChatPanel hint", () => {
  beforeEach(() => {
    pinia = createPinia();
    setActivePinia(pinia);
  });

  function patchEpisodes(count: number) {
    const indexStore = useIndexStore();
    const eps = Array.from({ length: count }, (_, i) => ({
      id: `p${String(i + 1).padStart(2, "0")}`,
      title: `第${i + 1}讲`,
      videoFile: `p${String(i + 1).padStart(2, "0")}.mp4`,
      transcriptFile: "",
      durationSec: 60,
      kind: "",
      segments: [],
    }));
    indexStore.$patch({
      index: { episodes: eps, chapters: [], textbook: { title: "t", author: "", pdfFile: "b.pdf", pageOffset: 0 } },
      courseId: "c",
      loaded: true,
    } as never);
  }

  it("keeps the video hint while the index is loading", () => {
    const wrapper = mountPanel();
    expect(wrapper.find(".chat-hint").text()).toContain("暂停视频后在这里提问");
  });

  it("keeps the video hint when the course has episodes", () => {
    patchEpisodes(2);
    const wrapper = mountPanel();
    expect(wrapper.find(".chat-hint").text()).toContain("暂停视频后在这里提问");
  });

  it("explains the textbook-only course when there are no episodes", () => {
    patchEpisodes(0);
    const wrapper = mountPanel();
    expect(wrapper.find(".chat-hint").text()).toContain("没有视频");
  });
});

describe("ChatPanel save-as-note", () => {
  beforeEach(async () => {
    pinia = createPinia();
    setActivePinia(pinia);
    localStorage.clear();
    const api = await import("../api");
    vi.mocked(api.saveChatNote).mockClear();
  });

  it("renames the panel to 论文导读 and saves an answer into the course notebook", async () => {
    const wrapper = mountPanel({ paper: true, courseId: "p1", courseTitle: "Mistral 7B" });
    await flushPromises(); // let onMounted restore() settle before seeding messages
    const store = useChatStore();
    store.sessionId = "s1";
    store.messages.push({ role: "user", text: "这篇论文的适用场景是什么？" });
    store.messages.push({ role: "assistant", text: "低秩适配适合…【推荐问题】\n- a\n- b" });
    await wrapper.vm.$nextTick();

    const button = wrapper.get('[data-role="save-note"]');
    expect(button.text()).toBe("保存为笔记");
    await button.trigger("click");
    await flushPromises();

    const api = await import("../api");
    expect(api.saveChatNote).toHaveBeenCalledWith({
      notebookId: "chat-p1",
      notebookTitle: "论文导读 · Mistral 7B",
      messageId: "s1-1",
      title: "这篇论文的适用场景是什么？",
      text: "低秩适配适合…",
    });
    expect(wrapper.get('[data-role="save-note"]').text()).toBe("已保存到笔记");
    expect(wrapper.get('[data-role="save-note"]').attributes("disabled")).toBeDefined();
  });

  it("surfaces a backend failure next to the button instead of clearing it silently", async () => {
    const api = await import("../api");
    vi.mocked(api.saveChatNote).mockRejectedValueOnce("找不到专题文献库。");
    const wrapper = mountPanel({ courseId: "c1", courseTitle: "信息论" });
    await flushPromises();
    const store = useChatStore();
    store.messages.push({ role: "user", text: "什么是熵？" });
    store.messages.push({ role: "assistant", text: "熵是…" });
    await wrapper.vm.$nextTick();
    await wrapper.get('[data-role="save-note"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[data-role="save-note-error"]').text()).toContain("找不到专题文献库");
    expect(wrapper.get('[data-role="save-note"]').text()).toBe("保存为笔记");
  });
});

describe("ChatPanel followup chips math", () => {
  it("renders \\(theta\\)-style math inside followup chips", async () => {
    pinia = createPinia();
    setActivePinia(pinia);
    const wrapper = mountPanel({ paper: true });
    await flushPromises();
    const store = useChatStore();
    store.messages.push({ role: "assistant", text: "正文。【推荐问题】\n- 控制器参数 \\(\\theta\\) 是什么？" });
    await wrapper.vm.$nextTick();
    const chip = wrapper.get('[data-role="followup"]');
    expect(chip.html()).toContain("katex");
    expect(chip.text()).not.toContain("\\(\\theta\\)");
  });
});

describe("ChatPanel generated-image lightbox", () => {
  const IMG_MD =
    "示意图如下\n\n![图](asset://localhost/%2FUsers%2Fhangl%2FLibrary%2FApplication%20Support%2Fcom.matrixstudy.app%2Fgenerated%2Fgen-1.png)";

  function seed(wrapper: ReturnType<typeof mount>) {
    const store = useChatStore();
    store.messages.push({ role: "assistant", text: IMG_MD });
    return wrapper.vm.$nextTick();
  }

  it("opens the lightbox with the decoded local path when the bubble image is clicked", async () => {
    pinia = createPinia();
    setActivePinia(pinia);
    const wrapper = mountPanel({ paper: true });
    await flushPromises();
    await seed(wrapper);
    expect(wrapper.find('[data-role="img-lightbox"]').exists()).toBe(false);

    const img = wrapper.get('[data-role="md-text"] img');
    expect(img.attributes("src")).toContain("asset://localhost/");
    await img.trigger("click");
    await wrapper.vm.$nextTick();

    const box = wrapper.get('[data-role="img-lightbox"]');
    expect(box.find("img").attributes("src")).toContain("asset://localhost/");
    expect(box.get('[data-action="save-original"]').text()).toBe("保存原图");
  });

  it("saves the original via the backend command and shows the destination", async () => {
    pinia = createPinia();
    setActivePinia(pinia);
    const wrapper = mountPanel({ paper: true });
    await flushPromises();
    await seed(wrapper);
    await wrapper.get('[data-role="md-text"] img').trigger("click");
    await wrapper.get('[data-action="save-original"]').trigger("click");
    await flushPromises();

    const api = await import("../api");
    expect(api.saveGeneratedImage).toHaveBeenCalledWith(
      "/Users/hangl/Library/Application Support/com.matrixstudy.app/generated/gen-1.png",
    );
    expect(wrapper.get('[data-role="save-tip"]').text()).toContain("已保存");
    expect(wrapper.get('[data-action="save-original"]').text()).toBe("保存原图");
  });

  it("reports cancellation instead of a failure when the dialog is dismissed", async () => {
    pinia = createPinia();
    setActivePinia(pinia);
    const api = await import("../api");
    vi.mocked(api.saveGeneratedImage).mockRejectedValueOnce("已取消保存");
    const wrapper = mountPanel({ paper: true });
    await flushPromises();
    await seed(wrapper);
    await wrapper.get('[data-role="md-text"] img').trigger("click");
    await wrapper.get('[data-action="save-original"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[data-role="save-tip"]').text()).toBe("已取消保存");
  });

  it("closes on Escape and on the close button", async () => {
    pinia = createPinia();
    setActivePinia(pinia);
    const wrapper = mountPanel({ paper: true });
    await flushPromises();
    await seed(wrapper);
    await wrapper.get('[data-role="md-text"] img').trigger("click");
    expect(wrapper.find('[data-role="img-lightbox"]').exists()).toBe(true);

    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-role="img-lightbox"]').exists()).toBe(false);

    await wrapper.get('[data-role="md-text"] img').trigger("click");
    await wrapper.get('[data-action="close-lightbox"]').trigger("click");
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[data-role="img-lightbox"]').exists()).toBe(false);
  });
});
