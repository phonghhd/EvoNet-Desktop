import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, it } from "node:test";
import { render } from "preact";
import { DpoFeedbackBar } from "../../src/components/DpoFeedbackBar";
import { EnterpriseConnectModal } from "../../src/components/EnterpriseConnectModal";
import { MarkdownView } from "../../src/components/MarkdownView";
import type {
  AppStateSummary,
  BootstrapPayload,
  ChatMessage,
  ChatSession,
  Citation,
  DpoFeedbackPayload,
  DpoOutboxStatus,
  OfficeBridgeStatus,
  PqcPinStatus,
} from "../../src/lib/types";
import { App } from "../../src/windows/main/App";
import { ChatTab } from "../../src/windows/main/tabs/ChatTab";
import { DocumentsTab } from "../../src/windows/main/tabs/DocumentsTab";
import { ModelsTab } from "../../src/windows/main/tabs/ModelsTab";
import { PromptsTab } from "../../src/windows/main/tabs/PromptsTab";
import { SettingsTab } from "../../src/windows/main/tabs/SettingsTab";
import { Sidebar } from "../../src/windows/main/tabs/Sidebar";
import { SolutionsTab } from "../../src/windows/main/tabs/SolutionsTab";
import { TopBar } from "../../src/windows/main/tabs/TopBar";
import { VisionTab } from "../../src/windows/main/tabs/VisionTab";
import {
  flushMicrotasks,
  installTestDom,
  type TestDomEnvironment,
} from "./dom-shim";

declare const __EVONET_DESKTOP_ROOT__: string;

function collectSourceFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectSourceFiles(full));
    } else if (/\.tsx?$/.test(entry.name)) {
      results.push(full);
    }
  }
  return results;
}

describe("Modular tab exports, Zero-CDN / Zero-innerHTML security & HITL preservation", () => {
  let env: TestDomEnvironment;

  beforeEach(() => {
    env = installTestDom();
  });

  afterEach(() => {
    render(null, env.root as unknown as Element);
    env.cleanup();
  });

  it("exports all modular tab & shell components cleanly", () => {
    const components = {
      App,
      Sidebar,
      TopBar,
      ChatTab,
      DocumentsTab,
      SolutionsTab,
      VisionTab,
      PromptsTab,
      ModelsTab,
      SettingsTab,
      MarkdownView,
      DpoFeedbackBar,
      EnterpriseConnectModal,
    };
    for (const [name, comp] of Object.entries(components)) {
      assert.equal(typeof comp, "function", `${name} must export a Preact component function`);
    }
  });

  it("enforces zero dangerouslySetInnerHTML, zero innerHTML, zero eval, zero CDN, and LOC budgets across src/", () => {
    const srcRoot = join(__EVONET_DESKTOP_ROOT__, "src");
    const files = collectSourceFiles(srcRoot);
    assert.ok(files.length >= 14, `expected modularized frontend sources, found ${files.length}`);

    for (const file of files) {
      const content = readFileSync(file, "utf8");
      const rel = file.slice(__EVONET_DESKTOP_ROOT__.length + 1);
      assert.ok(
        !content.includes("dangerouslySetInnerHTML"),
        `${rel} must NEVER use dangerouslySetInnerHTML`
      );
      assert.ok(
        !/\.innerHTML\b/.test(content),
        `${rel} must NEVER assign or read .innerHTML`
      );
      assert.ok(
        !/\beval\s*\(/.test(content) && !/new\s+Function\s*\(/.test(content),
        `${rel} must NEVER use eval() or new Function()`
      );
      assert.ok(
        !/(cdn\.jsdelivr\.net|unpkg\.com|cdnjs\.cloudflare\.com|fonts\.googleapis\.com)/.test(
          content
        ),
        `${rel} must uphold Zero-CDN CSP`
      );
    }

    const appLines = readFileSync(
      join(__EVONET_DESKTOP_ROOT__, "src/windows/main/App.tsx"),
      "utf8"
    ).split("\n").length;
    assert.ok(appLines < 650, `App.tsx must be < 650 LOC (got ${appLines})`);

    const tabsDir = join(__EVONET_DESKTOP_ROOT__, "src/windows/main/tabs");
    for (const f of readdirSync(tabsDir).filter((x) => x.endsWith(".tsx"))) {
      const loc = readFileSync(join(tabsDir, f), "utf8").split("\n").length;
      assert.ok(loc < 450, `tabs/${f} must be < 450 LOC (got ${loc})`);
    }
  });

  it("keeps MCP HITL approve/reject cards rendered OUTSIDE {streaming && ...} after stream finishes", async () => {
    const citation: Citation = {
      index: 1,
      doc_id: "doc-1",
      doc_name: "HopDong.pdf",
      location: "Trang 3",
      score: 0.9123,
      text: "Điều 8: Mức phạt vi phạm tối đa 8%.",
    };
    const msg: ChatMessage = {
      id: "m-1",
      session_id: "s-1",
      role: "assistant",
      content: "Đã kiểm tra điều khoản phạt [1].",
      model: "micro-core-edge",
      citations: [citation],
      dlp_action: null,
      dlp_masked_count: 0,
      rating: null,
      corrected_answer: null,
      created_at: "2026-12-26T00:00:00Z",
    };

    render(
      <ChatTab
        isEnt={true}
        state={null}
        bootstrap={null}
        model="micro-core-edge"
        messages={[msg]}
        prompts={[]}
        input=""
        streaming={false}
        streamDraft=""
        streamCitations={[]}
        liveTools={[]}
        pendingHitls={[
          {
            kind: "hitl_pending",
            toolName: "erp_create_po",
            approvalId: "hitl-777",
            reason: "Tạo đơn hàng > 50 triệu VNĐ cần xác nhận",
            payload: { amount: 65000000 },
          },
        ]}
        dlpBanner={null}
        onInputChange={() => {}}
        onSend={() => {}}
        onIngestDialog={() => {}}
        onSelectTab={() => {}}
        onOpenConnectModal={() => {}}
        onResolveHitl={() => {}}
        notify={() => {}}
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    // Even with streaming=false, HITL approval buttons MUST be present and actionable
    const approveBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Phê duyệt")
    );
    const rejectBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Từ chối")
    );
    assert.ok(approveBtn, "HITL Approve button must stay rendered when streaming=false");
    assert.ok(rejectBtn, "HITL Reject button must stay rendered when streaming=false");

    // Clicking citation pill opens accessible modal with role=dialog, aria-modal=true, and Escape closes it
    const citePill = env.root.findOne((el) => el.getAttribute("class") === "cite-pill");
    assert.ok(citePill);
    citePill.dispatchEvent("click");
    await flushMicrotasks();

    const dialog = env.root.findOne((el) => el.getAttribute("role") === "dialog");
    assert.ok(dialog, "Citation detail modal must have role='dialog'");
    assert.equal(dialog.getAttribute("aria-modal"), "true");

    (globalThis.window as unknown as { dispatchEvent: (t: string, e: Record<string, unknown>) => void }).dispatchEvent(
      "keydown",
      { key: "Escape" }
    );
    await flushMicrotasks();
    assert.equal(
      env.root.findOne((el) => el.getAttribute("role") === "dialog"),
      null,
      "Pressing Escape must close citation modal"
    );
  });

  it("respects MDM allow_personal_mode=false and filters sessions in Sidebar", async () => {
    const state: AppStateSummary = {
      mode: "enterprise",
      active_profile_id: "enterprise",
      device_id: "dev-01",
      enterprise_connected: true,
      enterprise_server_url: "https://ai.corp.vn",
      enterprise_organization: "EvoNet Corp",
      enterprise_username: "nv01",
      enterprise_role: "analyst",
      active_tenant_id: null,
      dlp_enabled: true,
      dlp_default_action: "mask",
      allow_personal_mode: false,
      allow_local_fallback: true,
      pending_dpo_outbox: 2,
      shortcut: "Alt+Space",
      pqc: {
        local_vault_aes256_gcm: true,
        fips_203_mlkem768_ready: true,
        fips_204_mldsa65_ready: true,
        enterprise_pqc_e2ee_active: true,
        studio_kem_fingerprint: "abcdef0123456789",
        studio_mldsa65_fingerprint: "9876543210fedcba",
      },
    };
    const sessions: ChatSession[] = [
      {
        id: "s1",
        title: "Rà soát hợp đồng thuê nhà",
        mode: "enterprise",
        tenant_id: null,
        model: "micro-core-edge",
        created_at: "2026-12-26T00:00:00Z",
        updated_at: "2026-12-26T00:00:00Z",
        message_count: 2,
      },
      {
        id: "s2",
        title: "Hóa đơn VAT quý 4",
        mode: "enterprise",
        tenant_id: null,
        model: "micro-core-edge",
        created_at: "2026-12-26T00:00:00Z",
        updated_at: "2026-12-26T00:00:00Z",
        message_count: 1,
      },
    ];

    // Validate DpoFeedbackPayload structural contract typing too
    const sampleDpo: DpoFeedbackPayload = {
      prompt: "p",
      response: "r",
      rating: "up",
      model: "micro-core-edge",
      source: "desktop_chat",
    };
    assert.equal(sampleDpo.source, "desktop_chat");

    render(
      <Sidebar
        tab="chat"
        isEnt={true}
        state={state}
        bootstrap={null}
        hwBundle={null}
        docsCount={3}
        promptsCount={5}
        sessions={sessions}
        activeSessionId="s1"
        onSelectTab={() => {}}
        onModeSwitch={() => {}}
        onNewSession={() => {}}
        onSelectSession={() => {}}
        onDeleteSession={() => {}}
        onOpenConnectModal={() => {}}
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    const personalBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("Cá nhân")
    );
    assert.ok(personalBtn);
    assert.equal(personalBtn.disabled, true, "MDM allow_personal_mode=false must disable Personal mode button");

    const searchInput = env.root.findOne(
      (el) => el.localName === "input" && el.getAttribute("aria-label") === "Tìm kiếm lịch sử trò chuyện"
    );
    assert.ok(searchInput);
    searchInput.value = "VAT";
    searchInput.dispatchEvent("input");
    await flushMicrotasks();

    const rows = env.root.findAll((el) => (el.getAttribute("class") || "").includes("session-row"));
    assert.equal(rows.length, 1);
    assert.ok(rows[0].textContent.includes("Hóa đơn VAT quý 4"));
    assert.ok(
      env.root.textContent.includes("🔒 MDM Locked"),
      "Sidebar must show visible MDM Locked badge when allow_personal_mode=false or mdm_enforced=true"
    );
  });

  it("renders '⏹ Dừng' stream cancel button in ChatTab while streaming=true and invokes onCancelStream", async () => {
    let cancelled = 0;
    render(
      <ChatTab
        isEnt={false}
        state={null}
        bootstrap={null}
        model="qwen2.5:7b"
        messages={[]}
        prompts={[]}
        input=""
        streaming={true}
        streamDraft="Đang tạo câu trả lời..."
        streamCitations={[]}
        liveTools={[]}
        pendingHitls={[]}
        dlpBanner={null}
        onInputChange={() => {}}
        onSend={() => {}}
        onCancelStream={() => {
          cancelled += 1;
        }}
        onIngestDialog={() => {}}
        onSelectTab={() => {}}
        onOpenConnectModal={() => {}}
        onResolveHitl={() => {}}
        notify={() => {}}
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    const stopBtn = env.root.findOne(
      (el) => el.localName === "button" && el.textContent.includes("⏹ Dừng")
    );
    assert.ok(stopBtn, "ChatTab must render '⏹ Dừng' button while streaming=true");
    stopBtn.dispatchEvent("click");
    await flushMicrotasks();
    assert.equal(cancelled, 1, "Clicking '⏹ Dừng' must invoke onCancelStream");
  });

  it("renders Enterprise model selector dropdown in TopBar with all bootstrap.models and triggers onEnterpriseModelChange", async () => {
    const bootstrap: BootstrapPayload = {
      edition: "Enterprise",
      organization: "EvoNet VN",
      vietnamese_ai_version: "31.3.0",
      profile: { username: "admin@evonet.vn", role: "admin", mfa_enabled: true },
      tenants: [{ tenant_id: "t1", name: "Pháp chế", tier: "pro" }],
      dlp_policy: { enabled: true, default_action: "mask", custom_rules: [] },
      prompts: [],
      mcp_tools: [],
      models: [
        { id: "micro-core-edge", name: "Micro Core Edge", provider: "evonet", default: true },
        { id: "qwen2.5-72b-vn", name: "Qwen 2.5 72B VN", provider: "vllm", default: false },
      ],
      desktop_policy: {
        enforce_client_dlp: true,
        allow_local_fallback: true,
        allow_personal_mode: true,
        remote_wipe_on_revoke: true,
        session_ttl_sec: 86400,
      },
    };
    let selectedModel = "micro-core-edge";

    render(
      <TopBar
        isEnt={true}
        state={null}
        bootstrap={bootstrap}
        hwBundle={null}
        docsCount={0}
        runtime="ollama"
        model="qwen2.5:7b"
        enterpriseModel={selectedModel}
        enableRag={true}
        useMcpTools={false}
        toast={null}
        theme="dark"
        draggingFile={false}
        updateInfo={null}
        updateInstalling={false}
        updateProgress={null}
        updateBannerDismissed={false}
        onStateChange={() => {}}
        onRuntimeChange={() => {}}
        onModelChange={() => {}}
        onEnterpriseModelChange={(m) => {
          selectedModel = m;
        }}
        onEnableRagChange={() => {}}
        onUseMcpToolsChange={() => {}}
        onThemeToggle={() => {}}
        onInstallUpdate={() => {}}
        onDismissUpdateBanner={() => {}}
        onSelectTab={() => {}}
      />,
      env.root as unknown as Element
    );
    await flushMicrotasks();

    const modelSelect = env.root.findOne(
      (el) => el.localName === "select" && el.getAttribute("aria-label") === "Chọn mô hình Enterprise"
    );
    assert.ok(modelSelect, "TopBar must render Enterprise model <select>");
    const options = modelSelect.findAll((el) => el.localName === "option");
    assert.equal(options.length, 2, "Enterprise model dropdown must list all bootstrap.models");
    assert.equal(options[0].value, "micro-core-edge");
    assert.equal(options[1].value, "qwen2.5-72b-vn");

    modelSelect.value = "qwen2.5-72b-vn";
    modelSelect.dispatchEvent("change");
    await flushMicrotasks();
    assert.equal(selectedModel, "qwen2.5-72b-vn");
  });

  it("renders MDM Lock badge, PQC Pin MDM-lock vs TOFU reset, DPO Outbox retry, and Office Bridge TLS badge in SettingsTab", async () => {
    const origFetch = globalThis.fetch;
    const calledUrls: string[] = [];
    globalThis.fetch = (async (url: string | URL | Request) => {
      const u = String(url);
      calledUrls.push(u);
      if (u.endsWith("/api/dpo/outbox/retry")) {
        return new Response(JSON.stringify({ flushed: 1, remaining: 0, error: null }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      if (u.endsWith("/api/dpo/outbox")) {
        return new Response(JSON.stringify({ pending_count: 0, items: [] }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      if (u.endsWith("/api/security/pqc-pin/reset")) {
        return new Response(
          JSON.stringify({
            server_url: "https://tofu.corp.vn",
            pinned: false,
            source: "none",
            mdm_locked: false,
            ed25519_fingerprint: null,
            mldsa65_fingerprint: null,
            can_reset: false,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } }
        );
      }
      return new Response(JSON.stringify({ mode: "enterprise" }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }) as typeof fetch;

    try {
      const mdmState: AppStateSummary = {
        mode: "enterprise",
        active_profile_id: "enterprise",
        device_id: "dev-99",
        enterprise_connected: true,
        enterprise_server_url: "https://studio.corp.vn",
        enterprise_organization: "EvoNet Corp",
        enterprise_username: "nv01",
        enterprise_role: "admin",
        active_tenant_id: null,
        dlp_enabled: true,
        dlp_default_action: "mask",
        allow_personal_mode: false,
        allow_local_fallback: true,
        mdm_enforced: true,
        pending_dpo_outbox: 1,
        shortcut: "Alt+Space",
      };
      const mdmPin: PqcPinStatus = {
        server_url: "https://studio.corp.vn",
        pinned: true,
        source: "mdm",
        mdm_locked: true,
        ed25519_fingerprint: "aa".repeat(32),
        mldsa65_fingerprint: "bb".repeat(8),
        can_reset: false,
      };
      const outbox: DpoOutboxStatus = {
        pending_count: 1,
        items: [
          {
            id: 1,
            created_at: "2026-12-26T10:00:00Z",
            rating: "down",
            model: "micro-core-edge",
            attempts: 1,
            last_error: "offline",
          },
        ],
      };
      const tlsBridge: OfficeBridgeStatus = {
        running: true,
        bind_url: "https://127.0.0.1:17425",
        token: "evn_office_secret",
        taskpane_url: "https://127.0.0.1:17425/addin/taskpane.html",
        manifest_url: "https://127.0.0.1:17425/addin/manifest.xml",
        tls_enabled: true,
        tls_cert_path: "/tmp/office-bridge.crt",
        supported_apps: ["Microsoft Word"],
      };

      // Case A: MDM-locked PQC Pin + HTTPS TLS enabled
      render(
        <SettingsTab
          state={mdmState}
          theme="dark"
          officeBridge={tlsBridge}
          pqcPin={mdmPin}
          dpoOutbox={outbox}
          updateInfo={null}
          updateInstalling={false}
          updateProgress={null}
          onThemeToggle={() => {}}
          onStateChange={() => {}}
          onOfficeBridgeChange={() => {}}
          onUpdateInfoChange={() => {}}
          onInstallUpdate={() => {}}
          onEnterpriseDisconnected={() => {}}
          onOpenConnectModal={() => {}}
          notify={() => {}}
        />,
        env.root as unknown as Element
      );
      await flushMicrotasks();

      assert.ok(env.root.textContent.includes("🔒 MDM Locked"), "SettingsTab must render MDM Lock badge");
      assert.ok(env.root.textContent.includes("🔒 HTTPS TLS"), "SettingsTab must render Office Bridge HTTPS TLS badge");

      const resetBtnMdm = env.root.findOne(
        (el) => el.localName === "button" && el.textContent.includes("Đặt lại PQC Pin")
      );
      assert.ok(resetBtnMdm, "PQC pin reset button must be present");
      assert.equal(resetBtnMdm.disabled, true, "PQC pin reset button MUST be disabled when mdm_locked=true");

      const retryBtn = env.root.findOne(
        (el) => el.localName === "button" && el.textContent.includes("Đồng bộ lại DPO Outbox")
      );
      assert.ok(retryBtn, "DPO Outbox retry button must be rendered");
      retryBtn.dispatchEvent("click");
      await flushMicrotasks();
      assert.ok(
        calledUrls.some((u) => u.endsWith("/api/dpo/outbox/retry")),
        "Clicking DPO Outbox retry must call /api/dpo/outbox/retry"
      );

      // Case B: TOFU PQC Pin (can_reset=true, mdm_locked=false) + HTTP fallback warning
      const tofuPin: PqcPinStatus = {
        server_url: "https://tofu.corp.vn",
        pinned: true,
        source: "tofu",
        mdm_locked: false,
        ed25519_fingerprint: "cc".repeat(32),
        mldsa65_fingerprint: "dd".repeat(8),
        can_reset: true,
      };
      render(
        <SettingsTab
          state={{ ...mdmState, allow_personal_mode: true, mdm_enforced: false }}
          theme="dark"
          officeBridge={{ ...tlsBridge, tls_enabled: false, bind_url: "http://127.0.0.1:17425" }}
          pqcPin={tofuPin}
          dpoOutbox={{ pending_count: 0, items: [] }}
          updateInfo={null}
          updateInstalling={false}
          updateProgress={null}
          onThemeToggle={() => {}}
          onStateChange={() => {}}
          onOfficeBridgeChange={() => {}}
          onUpdateInfoChange={() => {}}
          onInstallUpdate={() => {}}
          onEnterpriseDisconnected={() => {}}
          onOpenConnectModal={() => {}}
          notify={() => {}}
        />,
        env.root as unknown as Element
      );
      await flushMicrotasks();

      const resetBtnTofu = env.root.findOne(
        (el) => el.localName === "button" && el.textContent.includes("Đặt lại PQC Pin")
      );
      assert.ok(resetBtnTofu);
      assert.equal(resetBtnTofu.disabled, false, "PQC pin reset button MUST be enabled for TOFU pin when can_reset=true");
      assert.ok(
        env.root.textContent.includes("setup_local_https.sh"),
        "Office Bridge HTTP fallback must display setup_local_https.sh guidance"
      );
      resetBtnTofu.dispatchEvent("click");
      await flushMicrotasks();
      assert.ok(
        calledUrls.some((u) => u.endsWith("/api/security/pqc-pin/reset")),
        "Clicking TOFU PQC reset must invoke /api/security/pqc-pin/reset"
      );
    } finally {
      globalThis.fetch = origFetch;
    }
  });
});
