/**
 * Zero-CDN Lightweight Markdown Renderer for EvoNet Desktop (< 3 KB).
 * Safely renders headings, bold, italic, inline code, fenced code blocks (with 1-click Copy),
 * Markdown tables (for Excel/Word RAG & VAT extraction), bullet/numbered lists, and blockquotes.
 * Zero innerHTML injection (pure Preact VDOM elements -> 100% XSS-safe).
 */

import type { ComponentChildren } from "preact";
import { useState } from "preact/hooks";

interface Props {
  content: string;
}

function CodeBlock({ lang, code }: { lang: string; code: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div class="md-code-wrap">
      <div class="md-code-hdr">
        <span>{lang || "code"}</span>
        <button
          type="button"
          class="btn btn-sm"
          style="padding:2px 8px;font-size:11px;"
          onClick={() => {
            if (navigator.clipboard) {
              navigator.clipboard.writeText(code).catch(() => {});
              setCopied(true);
              setTimeout(() => setCopied(false), 1600);
            }
          }}
        >
          {copied ? "✓ Đã copy" : "📋 Copy"}
        </button>
      </div>
      <pre class="md-pre"><code>{code}</code></pre>
    </div>
  );
}

function renderInline(text: string): ComponentChildren[] {
  const nodes: ComponentChildren[] = [];
  const pattern = /(\*\*[^*]+\*\*|`[^`]+`|\*[^*]+\*|\[\d+\])/g;
  let lastIdx = 0;
  let match: RegExpExecArray | null;
  let key = 0;

  while ((match = pattern.exec(text)) !== null) {
    if (match.index > lastIdx) {
      nodes.push(text.slice(lastIdx, match.index));
    }
    const tok = match[0];
    if (tok.startsWith("**") && tok.endsWith("**")) {
      nodes.push(<strong key={key++}>{tok.slice(2, -2)}</strong>);
    } else if (tok.startsWith("`") && tok.endsWith("`")) {
      nodes.push(<code key={key++} class="md-inline-code">{tok.slice(1, -1)}</code>);
    } else if (tok.startsWith("*") && tok.endsWith("*")) {
      nodes.push(<em key={key++}>{tok.slice(1, -1)}</em>);
    } else if (/^\[\d+\]$/.test(tok)) {
      nodes.push(<span key={key++} class="md-cite-tag">{tok}</span>);
    } else {
      nodes.push(tok);
    }
    lastIdx = pattern.lastIndex;
  }
  if (lastIdx < text.length) {
    nodes.push(text.slice(lastIdx));
  }
  return nodes;
}

export function MarkdownView({ content }: Props) {
  const lines = (content || "").replace(/\r\n/g, "\n").split("\n");
  const blocks: ComponentChildren[] = [];
  let i = 0;
  let key = 0;

  while (i < lines.length) {
    const line = lines[i];

    // 1. Fenced code block
    if (line.trim().startsWith("```")) {
      const lang = line.trim().slice(3).trim();
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      i++; // skip closing fence
      blocks.push(<CodeBlock key={key++} lang={lang} code={codeLines.join("\n")} />);
      continue;
    }

    // 2. Markdown table (| a | b | followed by | --- | --- |)
    if (
      line.trim().startsWith("|") &&
      i + 1 < lines.length &&
      /^\s*\|[\s:-]+\|/.test(lines[i + 1])
    ) {
      const parseRow = (r: string) =>
        r
          .trim()
          .replace(/^\|/, "")
          .replace(/\|$/, "")
          .split("|")
          .map((c) => c.trim());
      const headers = parseRow(line);
      i += 2; // skip header & separator
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim().startsWith("|")) {
        rows.push(parseRow(lines[i]));
        i++;
      }
      blocks.push(
        <div key={key++} class="md-table-wrap">
          <table class="md-table">
            <thead>
              <tr>
                {headers.map((h, idx) => (
                  <th key={idx}>{renderInline(h)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r, rIdx) => (
                <tr key={rIdx}>
                  {headers.map((_, cIdx) => (
                    <td key={cIdx}>{renderInline(r[cIdx] || "")}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
      continue;
    }

    // 3. Headings
    const hMatch = /^(#{1,4})\s+(.+)$/.exec(line.trim());
    if (hMatch) {
      const level = hMatch[1].length;
      const cls = level <= 2 ? "md-h2" : "md-h3";
      blocks.push(<div key={key++} class={cls}>{renderInline(hMatch[2])}</div>);
      i++;
      continue;
    }

    // 4. Blockquote
    if (line.trim().startsWith(">")) {
      const qLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith(">")) {
        qLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i++;
      }
      blocks.push(<blockquote key={key++} class="md-quote">{renderInline(qLines.join(" "))}</blockquote>);
      continue;
    }

    // 5. Unordered or Ordered List
    if (/^\s*(?:[-*•]|\d+\.)\s+/.test(line)) {
      const ordered = /^\s*\d+\.\s+/.test(line);
      const items: string[] = [];
      while (i < lines.length && /^\s*(?:[-*•]|\d+\.)\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*(?:[-*•]|\d+\.)\s+/, ""));
        i++;
      }
      const Tag = ordered ? "ol" : "ul";
      blocks.push(
        <Tag key={key++} class="md-list">
          {items.map((it, idx) => (
            <li key={idx}>{renderInline(it)}</li>
          ))}
        </Tag>
      );
      continue;
    }

    // 6. Blank line
    if (!line.trim()) {
      i++;
      continue;
    }

    // 7. Paragraph
    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].trim().startsWith("```") &&
      !lines[i].trim().startsWith("|") &&
      !/^#{1,4}\s+/.test(lines[i].trim()) &&
      !/^\s*(?:[-*•]|\d+\.)\s+/.test(lines[i])
    ) {
      para.push(lines[i]);
      i++;
    }
    blocks.push(
      <p key={key++} class="md-p">
        {renderInline(para.join("\n"))}
      </p>
    );
  }

  return <div class="md-root">{blocks}</div>;
}
