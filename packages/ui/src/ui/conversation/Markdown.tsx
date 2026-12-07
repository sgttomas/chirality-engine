import { memo, useId, type MouseEvent, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";

import { useStoreHandle } from "../../state/store";

/** The bit of a rendered Markdown tree the `#fragment` targets need. */
interface Node {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: Node[];
}

const textOf = (node: Node): string => node.value ?? (node.children ?? []).map(textOf).join("");

/** A heading's slug as GitHub makes it: lower case, without punctuation, spaces as hyphens. */
export const slug = (text: string) =>
  text
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc} -]/gu, "")
    .replace(/ /g, "-");

/** Marks each heading with its slug, a repeated one numbered as GitHub numbers it, and moves each
 * `id` (a footnote's and its reference's) to `data-fragment-target`, so a `#fragment` link finds its
 * target within the one Markdown block and two blocks never repeat an `id`. The footnotes' heading,
 * which each footnote reference names in `aria-describedby`, takes the block's own `labelId`, and is
 * a target as `footnote-label` too. Each target but a link (already focusable) takes `tabIndex: -1`,
 * so focus can move to it. */
function fragmentTargets(labelId: string) {
  return (tree: Node) => {
    const used = new Map<string, number>();
    const visit = (node: Node) => {
      if (node.type === "element" && /^h[1-6]$/.test(node.tagName ?? "")) {
        const base = slug(textOf(node));
        let name = base;
        while (used.has(name)) {
          const n = used.get(base)! + 1;
          used.set(base, n);
          name = `${base}-${n}`;
        }
        used.set(name, 0);
        node.properties = { ...node.properties, dataHeadingSlug: name, tabIndex: -1 };
      }
      if (node.type === "element" && node.properties?.id !== undefined) {
        const { id, ...rest } = node.properties;
        const focusable = node.tagName === "a" ? {} : { tabIndex: -1 };
        node.properties = { ...rest, ...focusable, dataFragmentTarget: String(id), ...(id === "footnote-label" ? { id: labelId } : {}) };
      }
      const described = node.properties?.ariaDescribedBy;
      if (Array.isArray(described)) {
        node.properties = { ...node.properties, ariaDescribedBy: described.map((d) => (d === "footnote-label" ? labelId : d)) };
      }
      node.children?.forEach(visit);
    };
    visit(tree);
  };
}

/** An address a browser opens: `http://` or `https://`. */
export const web = (href: string) => /^https?:\/\//i.test(href);

/** Scrolls to what a `#fragment` link names, a footnote or a heading, in the link's own Markdown
 * block, and moves focus there. A target named exactly as written comes before one named as decoded. */
function toTarget(e: MouseEvent<HTMLAnchorElement>, href: string) {
  e.preventDefault();
  // A footnote's target keeps its percent-encoding (`[^café]`); a heading's slug does not.
  const raw = href.slice(1);
  let name = raw;
  try {
    name = decodeURIComponent(raw);
  } catch {
    // Not percent-encoded as it should be: the fragment as written.
  }
  const targets = [...(e.currentTarget.closest(".md")?.querySelectorAll("[data-fragment-target], [data-heading-slug]") ?? [])];
  const target =
    targets.find((t) => t.getAttribute("data-fragment-target") === raw) ??
    targets.find((t) => t.getAttribute("data-fragment-target") === name) ??
    targets.find((t) => t.getAttribute("data-heading-slug") === name.toLowerCase());
  target?.scrollIntoView?.({ block: "start" });
  if (target instanceof HTMLElement && (target.tabIndex >= 0 || target.hasAttribute("tabindex"))) target.focus({ preventScroll: true });
}

/** The agent's text as Markdown: web links open in the browser, `#fragment` links go to their
 * heading or footnote, and links to anything else (files beside a workflow) are shown as text. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  const store = useStoreHandle();
  const labelId = `${useId()}-footnote-label`;
  const link = ({
    href,
    children,
    "data-fragment-target": target,
    "aria-label": label,
    "aria-describedby": describedBy,
  }: {
    href?: string;
    children?: ReactNode;
    "data-fragment-target"?: string;
    "aria-label"?: string;
    "aria-describedby"?: string;
  }) => {
    if (href && web(href)) {
      return (
        <a
          href={href}
          onClick={(e) => {
            e.preventDefault();
            void store.attempt(() => store.host.openUrl(href));
          }}
        >
          {children}
        </a>
      );
    }
    if (href?.startsWith("#")) {
      return (
        <a href={href} data-fragment-target={target} aria-label={label} aria-describedby={describedBy} onClick={(e) => toTarget(e, href)}>
          {children}
        </a>
      );
    }
    if (!href) return <>{children}</>;
    return (
      <span className="md-ref" title={href}>
        {children}
      </span>
    );
  };
  return (
    <div className="md">
      <ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={[[fragmentTargets, labelId]]} components={{ a: link }}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
