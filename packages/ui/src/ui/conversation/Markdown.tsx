import { memo, type MouseEvent, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";

import { useStoreHandle } from "../../state/store";

/** The bit of a rendered Markdown tree the heading slugs need. */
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

/** Marks each heading with its slug, a repeated one numbered as GitHub numbers it, so a `#fragment`
 * link finds its heading within the one Markdown block. */
function headingSlugs() {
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
      node.children?.forEach(visit);
    };
    visit(tree);
  };
}

const web = (href: string) => /^https?:\/\//i.test(href);

/** Scrolls to the heading a `#fragment` link names, in the link's own Markdown block. */
function toHeading(e: MouseEvent<HTMLAnchorElement>, href: string) {
  e.preventDefault();
  let name = href.slice(1);
  try {
    name = decodeURIComponent(name);
  } catch {
    // Not percent-encoded as it should be: the fragment as written.
  }
  const block = e.currentTarget.closest(".md");
  const heading = [...(block?.querySelectorAll("[data-heading-slug]") ?? [])].find((h) => h.getAttribute("data-heading-slug") === name.toLowerCase());
  heading?.scrollIntoView?.({ block: "start" });
}

/** The agent's text as Markdown: web links open in the browser, `#fragment` links go to their
 * heading, and links to anything else (files beside a workflow) are shown as text. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  const store = useStoreHandle();
  const link = ({ href, children }: { href?: string; children?: ReactNode }) => {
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
        <a href={href} onClick={(e) => toHeading(e, href)}>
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
      <ReactMarkdown remarkPlugins={[remarkGfm]} rehypePlugins={[headingSlugs]} components={{ a: link }}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
