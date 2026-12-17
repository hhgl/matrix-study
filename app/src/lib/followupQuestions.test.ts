import { describe, expect, it } from "vitest";
import { splitFollowups } from "./followupQuestions";

describe("splitFollowups", () => {
  it("extracts numbered questions and strips them from the body", () => {
    const text = [
      "宏观解读……",
      "",
      "> 💡 **阶段提示**：回复「进入阶段二」。",
      "",
      "【推荐问题】",
      "1. 展开讲讲 Mistral 7B 中的滑动窗口注意力",
      "2. 2.5B token 的训练数据是怎么选的？",
      "3. 和 LLaMA 的成本对比如何",
    ].join("\n");
    const { body, questions } = splitFollowups(text);
    expect(body).toContain("宏观解读");
    expect(body).toContain("阶段提示");
    expect(body).not.toContain("【推荐问题】");
    expect(questions).toEqual([
      "展开讲讲 Mistral 7B 中的滑动窗口注意力",
      "2.5B token 的训练数据是怎么选的？",
      "和 LLaMA 的成本对比如何",
    ]);
  });

  it("tolerates bullets, blank lines and CRLF", () => {
    const text = "回答。\r\n【推荐问题】\r\n- 问题A\r\n\r\n· 问题B\r\n3) 问题C\r\n4. 超出第四个";
    const { questions } = splitFollowups(text);
    expect(questions).toEqual(["问题A", "问题B", "问题C"]);
  });

  it("returns the text unchanged without the marker", () => {
    const { body, questions } = splitFollowups("普通回答，没有推荐块。");
    expect(body).toBe("普通回答，没有推荐块。");
    expect(questions).toEqual([]);
  });

  it("keeps the marker inside the body when it appears mid-text", () => {
    // lastIndexOf wins: only the LAST marker opens the suggestions block.
    const text = "【推荐问题】被引用了一次\n\n回答\n\n【推荐问题】\n1. 真问题";
    const { body, questions } = splitFollowups(text);
    expect(body).toContain("被引用了一次");
    expect(questions).toEqual(["真问题"]);
  });
});
