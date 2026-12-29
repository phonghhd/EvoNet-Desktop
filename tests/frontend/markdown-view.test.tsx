import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, it } from "node:test";
import { render } from "preact";
import { MarkdownView } from "../../src/components/MarkdownView";
import { installTestDom, type TestDomEnvironment } from "./dom-shim";

describe("MarkdownView XSS safety & rendering", () => {
  let env: TestDomEnvironment;

  beforeEach(() => {
    env = installTestDom();
  });

  afterEach(() => {
    render(null, env.root as unknown as Element);
    env.cleanup();
  });

  it("neutralizes <script>, <img onerror>, <svg onload>, javascript:, and data:text/html payloads", () => {
    const hostile = [
      "<script>alert('xss')</script>",
      "<img src=x onerror=alert(1)>",
      "<svg onload=alert(2)>",
      "[Click me](javascript:alert(3))",
      "javascript:alert(4)",
      "data:text/html,<script>alert(5)</script>",
      "| Header | Link |",
      "| --- | --- |",
      "| <img src=x onerror=alert(6)> | [bad](javascript:void(0)) |",
    ].join("\n");

    render(<MarkdownView content={hostile} />, env.root as unknown as Element);

    // Must NEVER create executable or link-injected DOM elements
    assert.equal(env.root.findAll((el) => el.localName === "script").length, 0);
    assert.equal(env.root.findAll((el) => el.localName === "img").length, 0);
    assert.equal(env.root.findAll((el) => el.localName === "svg").length, 0);
    assert.equal(env.root.findAll((el) => el.localName === "iframe").length, 0);
    assert.equal(env.root.findAll((el) => el.localName === "a").length, 0);

    // Serialized HTML must escape angle brackets so raw tags are strictly inert text
    const html = env.root.toHtml();
    assert.ok(!html.includes("<script>"), "raw <script> tag must not exist in output");
    assert.ok(!html.includes("<img "), "raw <img> tag must not exist in output");
    assert.ok(!html.includes("href=\"javascript:"), "javascript: href must not exist");
    assert.ok(!html.includes("href=\"data:text/html"), "data:text/html href must not exist");
    assert.ok(html.includes("&lt;script&gt;alert('xss')&lt;/script&gt;"));
    assert.ok(html.includes("&lt;img src=x onerror=alert(1)&gt;"));
  });

  it("renders headings, bold, italic, inline code, citation tags, lists, and blockquotes", () => {
    const md = [
      "# Tiêu đề cấp 1",
      "### Tiêu đề cấp 3",
      "> Trích dẫn **Nghị định 13** với *in nghiêng* và `DLP` [1]",
      "",
      "- Mục một",
      "- Mục hai",
      "",
      "1. Bước một",
      "2. Bước hai",
    ].join("\n");

    render(<MarkdownView content={md} />, env.root as unknown as Element);

    const h2 = env.root.findAll((el) => el.getAttribute("class") === "md-h2");
    const h3 = env.root.findAll((el) => el.getAttribute("class") === "md-h3");
    assert.equal(h2.length, 1);
    assert.equal(h2[0].textContent, "Tiêu đề cấp 1");
    assert.equal(h3.length, 1);
    assert.equal(h3[0].textContent, "Tiêu đề cấp 3");

    const quote = env.root.findOne((el) => el.localName === "blockquote");
    assert.ok(quote, "should render blockquote");
    assert.equal(quote.findOne((el) => el.localName === "strong")?.textContent, "Nghị định 13");
    assert.equal(quote.findOne((el) => el.localName === "em")?.textContent, "in nghiêng");
    assert.equal(quote.findOne((el) => el.localName === "code")?.textContent, "DLP");
    assert.equal(
      quote.findOne((el) => el.getAttribute("class") === "md-cite-tag")?.textContent,
      "[1]"
    );

    const ul = env.root.findOne((el) => el.localName === "ul");
    const ol = env.root.findOne((el) => el.localName === "ol");
    assert.equal(ul?.findAll((el) => el.localName === "li").length, 2);
    assert.equal(ol?.findAll((el) => el.localName === "li").length, 2);
  });

  it("renders fenced code blocks with language badge and inert text content", () => {
    const md = [
      "```rust",
      "fn main() { println!(\"<script>safe</script>\"); }",
      "```",
    ].join("\n");

    render(<MarkdownView content={md} />, env.root as unknown as Element);

    const codeWrap = env.root.findOne((el) => el.getAttribute("class") === "md-code-wrap");
    assert.ok(codeWrap);
    assert.equal(codeWrap.findOne((el) => el.localName === "span")?.textContent, "rust");
    const preCode = codeWrap.findOne((el) => el.localName === "code");
    assert.equal(preCode?.textContent, "fn main() { println!(\"<script>safe</script>\"); }");
    assert.equal(env.root.findAll((el) => el.localName === "script").length, 0);
  });

  it("renders Markdown tables accurately for Vietnamese invoices/RAG", () => {
    const md = [
      "| Hạng mục | Số tiền (VNĐ) |",
      "| --- | ---: |",
      "| **Phí dịch vụ** | `10,000,000` |",
      "| Thuế VAT 10% | 1,000,000 [2] |",
    ].join("\n");

    render(<MarkdownView content={md} />, env.root as unknown as Element);

    const table = env.root.findOne((el) => el.localName === "table");
    assert.ok(table);
    const ths = table.findAll((el) => el.localName === "th").map((e) => e.textContent);
    assert.deepEqual(ths, ["Hạng mục", "Số tiền (VNĐ)"]);
    const bodyRows = table
      .findOne((el) => el.localName === "tbody")
      ?.findAll((el) => el.localName === "tr");
    assert.equal(bodyRows?.length, 2);
    assert.equal(bodyRows?.[0].findOne((el) => el.localName === "strong")?.textContent, "Phí dịch vụ");
    assert.equal(bodyRows?.[1].findOne((el) => el.getAttribute("class") === "md-cite-tag")?.textContent, "[2]");
  });
});
