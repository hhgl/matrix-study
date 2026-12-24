import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import ReportDialog from "./ReportDialog.vue";

describe("ReportDialog", () => {
  const props = {
    format: "interactive" as const,
    template: "学习概览",
    templateDescription: "结合 Studio 内容总结关键概念，帮助您学习",
  };

  it("renders the two formats and the template, and emits format, close and generate", async () => {
    const w = mount(ReportDialog, { props });
    expect(w.text()).toContain("创建报告");
    expect(w.text()).toContain("互动式");
    expect(w.text()).toContain("新功能");
    expect(w.text()).toContain("文档");
    expect(w.text()).toContain("学习概览");
    expect(w.text()).toContain("结合 Studio 内容总结关键概念");

    const formats = w.findAll('[data-role="report-format"]');
    expect(formats.length).toBe(2);
    expect(formats[0].classes()).toContain("selected");
    await formats[1].trigger("click");
    expect(w.emitted("update:format")).toEqual([["document"]]);

    await w.get('[data-action="generate"]').trigger("click");
    expect(w.emitted("generate")).toBeTruthy();
    await w.get('[data-action="later"]').trigger("click");
    expect(w.emitted("close")).toBeTruthy();
    await w.get('[data-action="close-dialog"]').trigger("click");
    expect(w.emitted("close")).toHaveLength(2);
    w.unmount();
  });

  it("edits the template name and description", async () => {
    const w = mount(ReportDialog, { props });
    await w.get('[data-action="edit-template"]').trigger("click");
    await w.get('[data-role="report-template-name"]').setValue("专题速览");
    expect(w.emitted("update:template")).toEqual([["专题速览"]]);
    await w.get('[data-role="report-template-description"]').setValue("只看核心结论");
    expect(w.emitted("update:templateDescription")).toEqual([["只看核心结论"]]);
    await w.get('[data-action="save-template"]').trigger("click");
    expect(w.find('[data-action="edit-template"]').exists()).toBe(true);
    w.unmount();
  });
});
