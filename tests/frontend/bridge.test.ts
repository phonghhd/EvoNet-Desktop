import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, it } from "node:test";
import { bridge, isTauriRuntime } from "../../src/lib/bridge";
import type { ChatStreamEvent } from "../../src/lib/types";

interface FakeStorage {
  getItem(k: string): string | null;
  setItem(k: string, v: string): void;
  removeItem(k: string): void;
  clear(): void;
}

function createMemoryStorage(): FakeStorage {
  const map = new Map<string, string>();
  return {
    getItem: (k) => (map.has(k) ? map.get(k)! : null),
    setItem: (k, v) => {
      map.set(k, String(v));
    },
    removeItem: (k) => {
      map.delete(k);
    },
    clear: () => {
      map.clear();
    },
  };
}

describe("bridge.ts dev-token handling & SSE transport", () => {
  const origWindow = (globalThis as Record<string, unknown>).window;
  const origSessionStorage = (globalThis as Record<string, unknown>).sessionStorage;
  const origFetch = globalThis.fetch;

  let storage: FakeStorage;
  let replacedUrls: string[];
  let fakeWindow: Record<string, unknown>;

  beforeEach(() => {
    storage = createMemoryStorage();
    replacedUrls = [];
    fakeWindow = {
      location: { hash: "", pathname: "/", search: "" },
      history: {
        replaceState: (_state: unknown, _title: string, url: string) => {
          replacedUrls.push(url);
          const hashIdx = url.indexOf("#");
          (fakeWindow.location as { hash: string }).hash =
            hashIdx >= 0 ? url.slice(hashIdx) : "";
        },
      },
    };
    (globalThis as Record<string, unknown>).window = fakeWindow;
    (globalThis as Record<string, unknown>).sessionStorage = storage;
  });

  afterEach(() => {
    globalThis.fetch = origFetch;
    if (origWindow === undefined) {
      delete (globalThis as Record<string, unknown>).window;
    } else {
      (globalThis as Record<string, unknown>).window = origWindow;
    }
    if (origSessionStorage === undefined) {
      delete (globalThis as Record<string, unknown>).sessionStorage;
    } else {
      (globalThis as Record<string, unknown>).sessionStorage = origSessionStorage;
    }
  });

  it("extracts #dev_token=..., persists to sessionStorage, scrubs URL hash, and sends X-EvoNet-Dev-Token header", async () => {
    (fakeWindow.location as { hash: string; pathname: string; search: string }).hash =
      "#dev_token=secret%2Btok_123&view=chat";
    (fakeWindow.location as { hash: string; pathname: string; search: string }).pathname =
      "/index.html";

    const seenHeaders: Record<string, string>[] = [];
    globalThis.fetch = (async (_url: string | URL | Request, init?: RequestInit) => {
      seenHeaders.push((init?.headers as Record<string, string>) || {});
      return new Response(JSON.stringify({ mode: "personal" }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }) as typeof fetch;

    await bridge.getAppState();

    assert.equal(seenHeaders.length, 1);
    assert.equal(seenHeaders[0]["X-EvoNet-Dev-Token"], "secret+tok_123");
    assert.equal(storage.getItem("evonet_dev_token"), "secret+tok_123");
    assert.equal(replacedUrls.length, 1);
    assert.ok(!replacedUrls[0].includes("dev_token"), `dev_token must be scrubbed from history URL: ${replacedUrls[0]}`);
    assert.equal(replacedUrls[0], "/index.html#view=chat");

    // Subsequent call without hash still reads token from sessionStorage
    await bridge.listSessions();
    assert.equal(seenHeaders[1]["X-EvoNet-Dev-Token"], "secret+tok_123");
  });

  it("falls back to window.__EVONET_DEV_TOKEN__ and omits header when no token is configured", async () => {
    const seenHeaders: Record<string, string>[] = [];
    globalThis.fetch = (async (_url: string | URL | Request, init?: RequestInit) => {
      seenHeaders.push((init?.headers as Record<string, string>) || {});
      return new Response(JSON.stringify([]), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }) as typeof fetch;

    // 1. No token anywhere -> X-EvoNet-Dev-Token must NOT be attached
    await bridge.listPrompts();
    assert.equal("X-EvoNet-Dev-Token" in seenHeaders[0], false);

    // 2. Global injected dev token fallback
    fakeWindow.__EVONET_DEV_TOKEN__ = "  win-global-tok-999  ";
    await bridge.listPrompts();
    assert.equal(seenHeaders[1]["X-EvoNet-Dev-Token"], "win-global-tok-999");

    // 3. sessionStorage fallback when window global is cleared
    delete fakeWindow.__EVONET_DEV_TOKEN__;
    storage.setItem("evonet_dev_token", "stored-session-tok-777");
    await bridge.listPrompts();
    assert.equal(seenHeaders[2]["X-EvoNet-Dev-Token"], "stored-session-tok-777");
  });

  it("detects Tauri runtime accurately via window.__TAURI_INTERNALS__", () => {
    assert.equal(isTauriRuntime(), false);
    fakeWindow.__TAURI_INTERNALS__ = {};
    assert.equal(isTauriRuntime(), true);
  });

  it("attaches X-EvoNet-Dev-Token on SSE streamChat and parses token/hitl_pending frames", async () => {
    storage.setItem("evonet_dev_token", "sse-dev-token");
    const seenHeaders: Record<string, string>[] = [];

    const ssePayload = [
      ": keepalive",
      'data: {"type":"token","delta":"Xin chào "}',
      'data: {"type":"token","delta":"Việt Nam"}',
      'data: {"type":"hitl_pending","approval_id":"appr-1","tool_name":"send_email","arguments":{"to":"a@b.vn"},"reason":"Gửi email ngoài công ty"}',
      "data: not-valid-json-ignored",
      "",
    ].join("\n");

    globalThis.fetch = (async (_url: string | URL | Request, init?: RequestInit) => {
      seenHeaders.push((init?.headers as Record<string, string>) || {});
      const stream = new ReadableStream({
        start(controller) {
          controller.enqueue(new TextEncoder().encode(ssePayload));
          controller.close();
        },
      });
      return new Response(stream, {
        status: 200,
        headers: { "Content-Type": "text/event-stream" },
      });
    }) as typeof fetch;

    const events: ChatStreamEvent[] = [];
    await bridge.streamChat(
      {
        sessionId: "s1",
        message: "Chào",
        runtime: "ollama",
        model: "qwen2.5:7b",
        enableRag: true,
        useMcpTools: true,
      },
      (ev) => events.push(ev)
    );

    assert.equal(seenHeaders[0]["X-EvoNet-Dev-Token"], "sse-dev-token");
    assert.equal(events.length, 3);
    assert.deepEqual(events[0], { type: "token", delta: "Xin chào " });
    assert.deepEqual(events[1], { type: "token", delta: "Việt Nam" });
    assert.equal(events[2].type, "hitl_pending");
    if (events[2].type === "hitl_pending") {
      assert.equal(events[2].approval_id, "appr-1");
      assert.equal(events[2].tool_name, "send_email");
    }
  });

  it("wires cancelChatStream, PQC Pin status/reset, and DPO Outbox status/retry endpoints", async () => {
    storage.setItem("evonet_dev_token", "wave4-tok");
    const requests: Array<{ url: string; method: string; body?: string }> = [];
    globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
      const u = String(url);
      requests.push({
        url: u,
        method: init?.method || "GET",
        body: typeof init?.body === "string" ? init.body : undefined,
      });
      if (u.endsWith("/api/chat/cancel")) {
        return new Response(JSON.stringify({ cancelled: true }), { status: 200 });
      }
      if (u.endsWith("/api/security/pqc-pin") || u.endsWith("/api/security/pqc-pin/reset")) {
        return new Response(
          JSON.stringify({
            server_url: "https://studio.vn",
            pinned: false,
            source: "none",
            mdm_locked: false,
            ed25519_fingerprint: null,
            mldsa65_fingerprint: null,
            can_reset: false,
          }),
          { status: 200 }
        );
      }
      if (u.endsWith("/api/dpo/outbox")) {
        return new Response(JSON.stringify({ pending_count: 0, items: [] }), { status: 200 });
      }
      if (u.endsWith("/api/dpo/outbox/retry")) {
        return new Response(JSON.stringify({ flushed: 2, remaining: 0, error: null }), { status: 200 });
      }
      return new Response("{}", { status: 200 });
    }) as typeof fetch;

    assert.equal(await bridge.cancelChatStream("s-123"), true);
    const pin = await bridge.getPqcPinStatus();
    assert.equal(pin.source, "none");
    await bridge.resetPqcPin();
    const outbox = await bridge.getDpoOutboxStatus();
    assert.equal(outbox.pending_count, 0);
    const flush = await bridge.retryDpoOutbox();
    assert.equal(flush.flushed, 2);
    assert.equal(requests.length, 5);
    assert.ok(requests[0].url.endsWith("/api/chat/cancel"));
    assert.ok(requests[0].body?.includes("s-123"));
  });
});
