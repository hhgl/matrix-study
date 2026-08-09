import { describe, it, expect, vi, beforeEach } from "vitest";
import { useLlmConfig, resetLlmConfigState } from "./useLlmConfig";
import type { LlmConfig } from "../api";

// Mock the api module so we don't hit the real Tauri backend.
vi.mock("../api", () => ({
  getLlmConfig: vi.fn(),
  reloadLlmConfig: vi.fn(),
}));

import { getLlmConfig, reloadLlmConfig } from "../api";

const sample: LlmConfig = {
  providerName: "volark-coding",
  baseUrl: "https://api.example.test/anthropic",
  model: "MiniMax-M2.7-highspeed",
  hasToken: true,
  vision: false,
};

const sampleVision: LlmConfig = {
  ...sample,
  model: "MiniMax-M3[1M]",
  vision: true,
};

describe("useLlmConfig", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetLlmConfigState();
  });

  it("starts empty and exposes load/reload", () => {
    const ctrl = useLlmConfig();
    expect(ctrl.config.value).toBeNull();
    expect(ctrl.loading.value).toBe(false);
    expect(ctrl.error.value).toBe("");
    expect(typeof ctrl.load).toBe("function");
    expect(typeof ctrl.reload).toBe("function");
  });

  it("load() fetches the current config via getLlmConfig", async () => {
    vi.mocked(getLlmConfig).mockResolvedValueOnce(sample);
    const ctrl = useLlmConfig();
    await ctrl.load();
    expect(getLlmConfig).toHaveBeenCalledTimes(1);
    expect(ctrl.config.value).toEqual(sample);
    expect(ctrl.error.value).toBe("");
  });

  it("reload() re-fetches via reloadLlmConfig (picks up ccSwitch changes)", async () => {
    vi.mocked(reloadLlmConfig).mockResolvedValueOnce(sampleVision);
    const ctrl = useLlmConfig();
    await ctrl.reload();
    expect(reloadLlmConfig).toHaveBeenCalledTimes(1);
    expect(ctrl.config.value).toEqual(sampleVision);
    expect(ctrl.config.value?.vision).toBe(true);
  });

  it("captures errors from the backend without throwing", async () => {
    vi.mocked(getLlmConfig).mockRejectedValueOnce(new Error("db locked"));
    const ctrl = useLlmConfig();
    await ctrl.load();
    expect(ctrl.config.value).toBeNull();
    expect(ctrl.error.value).toBe("db locked");
    expect(ctrl.loading.value).toBe(false);
  });
});