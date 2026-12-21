# OpenAI 兼容协议支持

日期：2026-12-21　状态：已批准（b475 方案 + 本文档裁决）

## 背景与动机

timicc 中转令牌所在分组只允许 OpenAI 格式：`/v1/messages` 返回
`permission_error: This group does not allow /v1/messages dispatch`，
`/v1/chat/completions` 正常。MatrixStudy 与 Claude Code 都只说 Anthropic
Messages 协议，因此这类中转当前不可用。目标：LLM 层加 OpenAI
chat-completions 协议分支，使 timicc、ccSwitch codex 条目（DeepSeek/火山/OpenAI
Official/Ollama）都能被应用选用。

协议判定表（决策依据）：

| 入口 | 类型 | 协议 |
|---|---|---|
| ccSwitch `app_type='codex'` 条目（toml wire_api="chat"） | 供应商标记 | OpenAI |
| ccSwitch `app_type='claude'` 条目 | 供应商标记 | Anthropic |
| `provider_protocols.json` 命中 provider_id | 供应商标记 | 指定值 |
| `model_providers` 下 path+model 命中 `protocols.json` | 模型级覆盖 | 指定值 |
| 其他 | 推断 | Anthropic |

## 改动清单（实现顺序）

1. **协议枚举与 endpoint**（`app/src-tauri/src/llm.rs`）
   - `Protocol` 枚举，`Default = Anthropic`；`ChatEndpoint` 加 `protocol`
     字段；所有构造点补 `Protocol::Anthropic`。
   - URL 分派：`/v1/chat/completions`（OpenAI）vs `/v1/messages`；
     头部仅 Bearer（去掉 anthropic-version / x-api-key）。
   - 请求体映射：system→首条 system 消息；图片→
     `{type:"image_url",image_url:{url:"data:<mime>;base64,..."}}`；
     工具→`tools:[{type:"function",function:{name,description,parameters}}]`。
   - SSE：OpenAI 无 `event:` 行，纯 `data:`；`delta.content`→TextDelta，
     `finish_reason:"length"`→Truncated，`[DONE]`→Done，chunk `usage`→Usage。
     复用现有 `SseEvent`，下游零改动。`stream_options:{"include_usage":true}`。
   - 非流式回复：`choices[0].message.content` + `tool_calls`（arguments 为
     JSON 字符串，需解析成 Value）；stop_reason 映射 length→"max_tokens"。
   - `stream_chat_with_body` 的 body 重写：传入 body 仅当协议匹配才信任，
     否则按 `ep.protocol` 重建（翻译等调用方自建 body 的场景）。
   - 工具循环消息互转：`ToolMsg::Anthropic(Value)` / `ToolMsg::OpenAi(Value)`
     + `to_anthropic()/to_openai()`；agent.rs 循环不改。
2. **目录层**（`ccs.rs` + `catalog.rs` + `catalog_test.rs`）
   - 解析 codex 条目：`auth.OPENAI_API_KEY`；config 里提取
     `base_url`（自管 provider 用 toml 行解析，不引 toml 依赖；内置 provider
     用内置 base_url）；提取顶层 `model`；wire_api="responses" 的条目跳过。
   - `ModelOption` 加 `protocol` 字段；catalog 按 (base_url, model) 去重时
     Anthropic 优先于 OpenAI。
3. **选择与自学习**（`settings.rs` + `selection.rs` + `service.rs`）
   - `ModelSelection` 加 `protocol`；`selected_endpoint()` 按它构造
     ChatEndpoint。
   - `provider_protocols.json`：`select_model` 若显式提供 protocol 则写入，
     否则沿用已存值；`selected_protocol()` 供调用方使用。
   - 熔断记录 provider_id（现记录 base_url，见 B）；`mark_failed()` 匹配到
     dispatch 权限错误时写 `protocol:"openai"` 并复跑 catalog。
4. **前端**（`ModelPicker.vue` + `useLlmConfig.ts` + `api/index.ts`）
   - `ModelOption` 加 `protocol`；条目角标「OA」；
     `selection = {providerId, model, protocol}`。
5. **集成测试**（`tests/catalog_parsing.rs`）
   - codex 条目解析进目录；timicc codex 条目端到端对话（`ignore`）。

## 决策记录

- **A ccSwitch 还是 provider_protocols.json？** 两者都要，优先级：ccSwitch
  codex 条目 > protocols.json > claude 默认 Anthropic。理由：ccSwitch 已有
  完整配置面（DeepSeek/火山/OpenAI Official/Ollama 都建好了 codex 条目），
  无需新配置入口；protocols.json 只兜底 claude 型但实际只支持 OpenAI 的
  例外（timicc 即是）。
- **B 熔断记 provider_id 还是 base_url？** provider_id。理由：协议由
  provider_id 决定，按 base_url 匹配会把该 base_url 下所有模型都翻成
  openai，跨供应商共享 base_url（timicc 多模型）时语义过宽；现网
  供应商条目无 base_url 冲突，风险可控。
- **C protocols.json 放 provider 级还是 model 级？** provider 级
  （model_providers 下 path 精确匹配）。理由：协议错配按供应商发生
  （整站只开一种 dispatch），模型级粒度无真实需求。
- **D TOML 解析引 toml crate 还是行解析？** 行解析。理由：只取
  `base_url`/`model` 两个键，引依赖不值；内置 provider 不需要解析。

## 回归红线

- Claude 路径行为不变（Anthropic 分支 diff 为零或纯字段传递）。
- 研究文献库选择（b473）：不越库搜索、无 8 篇上限，不回归。
- 模型选择器：分组、跟随 ccSwitch、Escape 关闭等交互不变。
- 全量测试绿：cargo test（lib + integration）+ npx vitest run + vue-tsc。
