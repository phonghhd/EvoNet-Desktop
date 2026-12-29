/**
 * Minimal zero-dependency DOM shim for testing Preact 10 components under Node 22 `node --test`.
 * Supports Preact's reconciler, hooks (`useState`, `useEffect`), attribute/style updates,
 * event listeners, querying, and HTML escaping serialization.
 */

import { options } from "preact";

function escapeHtml(str: string): string {
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export class FakeNode {
  nodeType: number;
  parentNode: FakeElement | null = null;
  childNodes: FakeNode[] = [];

  constructor(nodeType: number) {
    this.nodeType = nodeType;
  }

  get firstChild(): FakeNode | null {
    return this.childNodes[0] ?? null;
  }

  get nextSibling(): FakeNode | null {
    if (!this.parentNode) return null;
    const idx = this.parentNode.childNodes.indexOf(this);
    return idx >= 0 ? (this.parentNode.childNodes[idx + 1] ?? null) : null;
  }

  get textContent(): string {
    return "";
  }

  toHtml(): string {
    return "";
  }
}

export class FakeText extends FakeNode {
  data: string;

  constructor(data: string) {
    super(3);
    this.data = String(data ?? "");
  }

  get textContent(): string {
    return this.data;
  }

  toHtml(): string {
    return escapeHtml(this.data);
  }
}

export class FakeStyle {
  cssText = "";
  private props = new Map<string, string>();

  setProperty(name: string, value: string): void {
    if (!value) this.props.delete(name);
    else this.props.set(name, String(value));
  }

  toString(): string {
    if (this.cssText) return this.cssText;
    return [...this.props.entries()].map(([k, v]) => `${k}:${v}`).join(";");
  }
}

type EventListenerFn = (ev: FakeEvent) => void;

export interface FakeEvent {
  type: string;
  target: FakeElement;
  currentTarget?: FakeElement;
  key?: string;
  shiftKey?: boolean;
  defaultPrevented: boolean;
  propagationStopped: boolean;
  preventDefault(): void;
  stopPropagation(): void;
}

export class FakeElement extends FakeNode {
  localName: string;
  tagName: string;
  namespaceURI: string;
  style = new FakeStyle();
  value = "";
  checked = false;
  disabled = false;
  // Standard HTMLElement event handler IDL properties so Preact lowercases `onClick` -> `click`, etc.
  onclick: unknown = null;
  oninput: unknown = null;
  onchange: unknown = null;
  onkeydown: unknown = null;
  onkeyup: unknown = null;
  onsubmit: unknown = null;
  onfocus: unknown = null;
  onblur: unknown = null;
  private attrs = new Map<string, string>();
  private listeners = new Map<string, Set<EventListenerFn>>();

  constructor(tag: string, ns = "http://www.w3.org/1999/xhtml") {
    super(1);
    this.localName = tag.toLowerCase();
    this.tagName = tag.toUpperCase();
    this.namespaceURI = ns;
  }

  get attributes(): Array<{ name: string; value: string }> {
    return [...this.attrs.entries()].map(([name, value]) => ({ name, value }));
  }

  setAttribute(name: string, value: unknown): void {
    const strVal = String(value);
    this.attrs.set(name, strVal);
    if (name === "value") this.value = strVal;
    if (name === "disabled") this.disabled = value !== false && value !== "false";
    if (name === "checked") this.checked = value !== false && value !== "false";
  }

  getAttribute(name: string): string | null {
    if (name === "style") {
      const s = this.style.toString();
      return s || this.attrs.get("style") || null;
    }
    return this.attrs.get(name) ?? null;
  }

  removeAttribute(name: string): void {
    this.attrs.delete(name);
    if (name === "disabled") this.disabled = false;
    if (name === "checked") this.checked = false;
  }

  insertBefore<T extends FakeNode>(node: T, ref: FakeNode | null): T {
    if (node.parentNode) {
      node.parentNode.removeChild(node);
    }
    node.parentNode = this;
    if (ref) {
      const idx = this.childNodes.indexOf(ref);
      if (idx >= 0) {
        this.childNodes.splice(idx, 0, node);
        return node;
      }
    }
    this.childNodes.push(node);
    return node;
  }

  appendChild<T extends FakeNode>(node: T): T {
    return this.insertBefore(node, null);
  }

  removeChild<T extends FakeNode>(node: T): T {
    const idx = this.childNodes.indexOf(node);
    if (idx >= 0) {
      this.childNodes.splice(idx, 1);
      node.parentNode = null;
    }
    return node;
  }

  addEventListener(type: string, fn: EventListenerFn): void {
    if (!this.listeners.has(type)) this.listeners.set(type, new Set());
    this.listeners.get(type)!.add(fn);
  }

  removeEventListener(type: string, fn: EventListenerFn): void {
    this.listeners.get(type)?.delete(fn);
  }

  dispatchEvent(type: string, extra?: Partial<FakeEvent>): FakeEvent {
    const ev: FakeEvent = {
      type,
      target: this,
      currentTarget: this,
      defaultPrevented: false,
      propagationStopped: false,
      preventDefault() {
        this.defaultPrevented = true;
      },
      stopPropagation() {
        this.propagationStopped = true;
      },
      ...extra,
    };
    const handlers = this.listeners.get(type);
    if (handlers) {
      for (const fn of [...handlers]) {
        fn.call(this, ev);
      }
    }
    return ev;
  }

  scrollIntoView(): void {
    // no-op in headless test harness
  }

  get textContent(): string {
    return this.childNodes.map((c) => c.textContent).join("");
  }

  findAll(predicate: (el: FakeElement) => boolean): FakeElement[] {
    const out: FakeElement[] = [];
    const walk = (node: FakeNode) => {
      if (node instanceof FakeElement) {
        if (predicate(node)) out.push(node);
        for (const ch of node.childNodes) walk(ch);
      }
    };
    for (const ch of this.childNodes) walk(ch);
    return out;
  }

  findOne(predicate: (el: FakeElement) => boolean): FakeElement | null {
    return this.findAll(predicate)[0] ?? null;
  }

  toHtml(): string {
    const attrParts: string[] = [];
    const styleStr = this.style.toString();
    if (styleStr) {
      attrParts.push(`style="${escapeHtml(styleStr)}"`);
    }
    for (const [k, v] of this.attrs.entries()) {
      if (k === "style") continue;
      attrParts.push(`${k}="${escapeHtml(v)}"`);
    }
    if (this.disabled && !this.attrs.has("disabled")) {
      attrParts.push("disabled");
    }
    const attrText = attrParts.length ? " " + attrParts.join(" ") : "";
    const voidTags = new Set(["img", "input", "br", "hr"]);
    if (voidTags.has(this.localName)) {
      return `<${this.localName}${attrText} />`;
    }
    const inner = this.childNodes.map((c) => c.toHtml()).join("");
    return `<${this.localName}${attrText}>${inner}</${this.localName}>`;
  }
}

export interface TestDomEnvironment {
  root: FakeElement;
  cleanup: () => void;
}

export function installTestDom(): TestDomEnvironment {
  const prevDocument = (globalThis as Record<string, unknown>).document;
  const prevWindow = (globalThis as Record<string, unknown>).window;
  const prevRaf = options.requestAnimationFrame;

  const docEl = new FakeElement("html");
  const windowListeners = new Map<string, Set<EventListenerFn>>();

  const fakeDoc = {
    documentElement: docEl,
    createTextNode: (t: unknown) => new FakeText(String(t ?? "")),
    createElementNS: (ns: string, tag: string) => new FakeElement(tag, ns),
    createElement: (tag: string) => new FakeElement(tag),
  };

  const fakeWindow = {
    location: { hash: "", pathname: "/", search: "" },
    history: {
      replaceState: (_state: unknown, _title: string, url: string) => {
        const hashIdx = url.indexOf("#");
        fakeWindow.location.hash = hashIdx >= 0 ? url.slice(hashIdx) : "";
      },
    },
    addEventListener: (type: string, fn: EventListenerFn) => {
      if (!windowListeners.has(type)) windowListeners.set(type, new Set());
      windowListeners.get(type)!.add(fn);
    },
    removeEventListener: (type: string, fn: EventListenerFn) => {
      windowListeners.get(type)?.delete(fn);
    },
    dispatchEvent: (type: string, extra?: Partial<FakeEvent>) => {
      const set = windowListeners.get(type);
      if (!set) return;
      const ev = {
        type,
        target: docEl,
        defaultPrevented: false,
        propagationStopped: false,
        preventDefault() {
          this.defaultPrevented = true;
        },
        stopPropagation() {
          this.propagationStopped = true;
        },
        ...extra,
      };
      for (const fn of [...set]) fn(ev);
    },
  };

  options.requestAnimationFrame = (cb) => {
    setTimeout(cb, 0);
  };

  (globalThis as Record<string, unknown>).document = fakeDoc;
  (globalThis as Record<string, unknown>).window = fakeWindow;

  const root = new FakeElement("div");

  return {
    root,
    cleanup: () => {
      options.requestAnimationFrame = prevRaf;
      if (prevDocument === undefined) {
        delete (globalThis as Record<string, unknown>).document;
      } else {
        (globalThis as Record<string, unknown>).document = prevDocument;
      }
      if (prevWindow === undefined) {
        delete (globalThis as Record<string, unknown>).window;
      } else {
        (globalThis as Record<string, unknown>).window = prevWindow;
      }
    },
  };
}

export async function flushMicrotasks(): Promise<void> {
  await new Promise((r) => setTimeout(r, 15));
}
