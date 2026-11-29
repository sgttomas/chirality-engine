import { memo, type MouseEvent, type ReactNode } from "react";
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
 * target within the one Markdown block and two blocks never repeat an `id`. */
function fragmentTargets() {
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
        node.properties = { ...node.properties, dataHeadingSlug: name };
      }
      if (node.type === "element" && node.properties?.id !== undefined) {
        const { id, ...rest } = node.properties;
        node.properties = { ...rest, dataFragmentTarget: String(id) };
      }
      node.children?.forEach(visit);
    };
    visit(tree);
  };
}

const web = (href: string) => /^https?:\/\//i.test(href);

/** Scrolls to what a `#fragment` link names, a footnote or a heading, in the link's own Markdown block. */
function toTarget(e: MouseEvent<HTMLAnchorElement>, href: string) {
  e.preventDefault();
  let name = href.slice(1);
  try {
    name = decodeURIComponent(name);
  } catch {
    // Not percent-encoded as it should be: the fragment as written.
  }
  const targets = [...(e.currentTarget.closest(".md")?.querySelectorAll("[data-fragment-target], [data-heading-slug]") ?? [])];
  const target =
    targets.find((t) => t.getAttribute("data-fragment-target") === name) ??
    targets.find((t) => t.getAttribute("data-heading-slug") === name.toLowerCase());
  target?.scrollIntoView?.({ block: "start" });
}

/** The agent's text as Markdown: web links open in the browser, `#fragment` links go to their
 * heading or footnote, and links to anything else (files beside a workflow) are shown as text. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  const store = useStoreHandle();
  const link = ({ href, children, "data-fragment-target": target }: { href?: string; children?: ReactNode; "data-fragment-target"?: string }) => {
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
        <a href={href} data-fragment-target={target} onClick={(e) => toTarget(e, href)}>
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
      <ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={[fragmentTargets]} components={{ a: link }}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
