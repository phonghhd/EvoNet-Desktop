import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, it } from "node:test";
import { render } from "preact";
import { DpoFeedbackBar } from "../../src/components/DpoFeedbackBar";
import {
  flushMicrotasks,
  installTestDom,
  type TestDomEnvironment,
} from "./dom-shim";

describe("DpoFeedbackBar synchronization, error styling & payload formatting", () => {
  let env: TestDomEnvironment;
  const origFetch = globalThis.fetch;

  beforeEach(() => {
    env = installTestDom();
  });

  afterEach(() => {
    globalThis.fetch = origFetch;
    render(null, env.root as unknown as Element);
    env.cleanup();
  });

  it("synchronizes editor textarea buffer when `response` prop changes (QuickBar reuse / stream completion)", async () => {
    globalThis.fetch = (async () =>
      new Response(
        JSON.stringify({
          has_violations: false,
          action: "allow",
          total_matches: 0,
          sanitized_text: "",
          matches: [],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      )) as typeof fetch;

    render(
      <DpoFeedbackBar
        messageId="msg-1"
        prompt="Câu hỏi 1"
        response="Câu trả lời ban đầu"
        model="qwen2.5:7b"
        mode="personal"
        tenantId={null}
        source="desktop_quickbar"
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    // Open editor via "👎 Chưa chuẩn"
    const downBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Chưa chuẩn")
    );
    assert.ok(downBtn);
    downBtn.dispatchEvent("click");
    await flushMicrotasks();

    let ta = env.root.findOne((el) => el.localName === "textarea");
    assert.ok(ta);
    assert.equal(ta.value, "Câu trả lời ban đầu");

    // Re-render with updated response prop (simulating QuickBar reuse with a new answer)
    render(
      <DpoFeedbackBar
        messageId="msg-2"
        prompt="Câu hỏi 2"
        response="Câu trả lời hoàn toàn mới"
        model="qwen2.5:7b"
        mode="personal"
        tenantId={null}
        source="desktop_quickbar"
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    ta = env.root.findOne((el) => el.localName === "textarea");
    assert.ok(ta);
    assert.equal(ta.value, "Câu trả lời hoàn toàn mới");
  });

  it("formats DPO payload accurately and renders success status with var(--ok)", async () => {
    const captured: Array<{ url: string; body: Record<string, unknown> }> = [];
    globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
      captured.push({
        url: String(url),
        body: JSON.parse(String(init?.body || "{}")),
      });
      return new Response(
        JSON.stringify({
          delivered: true,
          queued_offline: false,
          dpo_recorded: true,
          dlp_sanitized: true,
          message: "Đã ghi nhận phản hồi DPO!",
        }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      );
    }) as typeof fetch;

    render(
      <DpoFeedbackBar
        messageId="m-42"
        prompt="Soạn công văn"
        response="Kính gửi Quý cơ quan..."
        model="micro-core-edge"
        mode="enterprise"
        tenantId="tenant-legal"
        source="desktop_chat"
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    const upBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Tốt")
    );
    assert.ok(upBtn);
    upBtn.dispatchEvent("click");
    await flushMicrotasks();

    assert.equal(captured.length, 1);
    assert.ok(captured[0].url.endsWith("/api/feedback"));
    assert.deepEqual(captured[0].body, {
      message_id: "m-42",
      prompt: "Soạn công văn",
      response: "Kính gửi Quý cơ quan...",
      rating: "up",
      model: "micro-core-edge",
      tenant_id: "tenant-legal",
      source: "desktop_chat",
    });

    const statusEl = env.root.findOne((el) => el.getAttribute("role") === "status");
    assert.ok(statusEl, "should render role=status on success");
    assert.equal(statusEl.textContent, "Đã ghi nhận phản hồi DPO!");
    assert.ok(
      (statusEl.getAttribute("style") || "").includes("var(--ok)"),
      "success message must use var(--ok)"
    );
  });

  it("renders error feedback with role='alert' and var(--danger) color variable on failure", async () => {
    globalThis.fetch = (async () =>
      new Response(JSON.stringify({ error: "Studio offline 503" }), {
        status: 503,
        headers: { "Content-Type": "application/json" },
      })) as typeof fetch;

    render(
      <DpoFeedbackBar
        messageId="m-99"
        prompt="Test prompt"
        response="Test response"
        model="qwen2.5:7b"
        mode="enterprise"
        tenantId="t1"
        source="desktop_chat"
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    const upBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Tốt")
    );
    assert.ok(upBtn);
    upBtn.dispatchEvent("click");
    await flushMicrotasks();

    const alertEl = env.root.findOne((el) => el.getAttribute("role") === "alert");
    assert.ok(alertEl, "error feedback must use role='alert'");
    assert.ok(alertEl.textContent.includes("Studio offline 503"));
    const style = alertEl.getAttribute("style") || "";
    assert.ok(style.includes("var(--danger)"), `expected var(--danger), got: ${style}`);
    assert.ok(!style.includes("var(--ok)"), "error state must NOT use var(--ok)");
  });

  it("submits trimmed corrected_answer when editing a DPO chosen pair", async () => {
    const requests: Array<{ url: string; body: Record<string, unknown> }> = [];
    globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
      const u = String(url);
      const body = JSON.parse(String(init?.body || "{}"));
      requests.push({ url: u, body });
      if (u.endsWith("/api/dlp/scan")) {
        return new Response(
          JSON.stringify({
            has_violations: false,
            action: "allow",
            total_matches: 0,
            sanitized_text: body.text,
            matches: [],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } }
        );
      }
      return new Response(
        JSON.stringify({
          delivered: true,
          queued_offline: false,
          dpo_recorded: true,
          dlp_sanitized: true,
          message: "Đã gửi cặp DPO!",
        }),
        { status: 200, headers: { "Content-Type": "application/json" } }
      );
    }) as typeof fetch;

    render(
      <DpoFeedbackBar
        messageId="m-edit"
        prompt="Phạt vi phạm tối đa?"
        response="Phạt 20%."
        model="micro-core-edge"
        mode="enterprise"
        tenantId="legal"
        source="desktop_chat"
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    const downBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Chưa chuẩn")
    );
    assert.ok(downBtn);
    downBtn.dispatchEvent("click");
    await flushMicrotasks();

    const ta = env.root.findOne((el) => el.localName === "textarea");
    assert.ok(ta);
    ta.value = "  Tối đa 8% theo Điều 301 Luật Thương mại 2005.  ";
    ta.dispatchEvent("input");
    await flushMicrotasks();

    const submitBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Gửi cặp DPO về Studio")
    );
    assert.ok(submitBtn);
    submitBtn.dispatchEvent("click");
    await flushMicrotasks();

    const fbReq = requests.find((r) => r.url.endsWith("/api/feedback"));
    assert.ok(fbReq, "should POST /api/feedback");
    assert.equal(fbReq.body.rating, "down");
    assert.equal(
      fbReq.body.corrected_answer,
      "Tối đa 8% theo Điều 301 Luật Thương mại 2005."
    );
    assert.equal(fbReq.body.source, "desktop_chat");
  });
});
