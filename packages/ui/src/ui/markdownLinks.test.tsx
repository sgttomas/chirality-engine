// Links in rendered Markdown: web links open in the browser; a workflow's links to the files beside
// it, and anything else the opener would refuse, are text; `#fragment` links go to their heading.
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Host } from "../engine/client";
import { Store, StoreContext } from "../state/store";
import { fakeEngine, testHost } from "../testing/render";
import { Markdown, slug } from "./conversation/Markdown";

/** The Markdown blocks given, over a host whose opener allows only web links, as the desktop's does. */
function show(...texts: string[]) {
  const openUrl = vi.fn<Host["openUrl"]>(async (url) => {
    if (!/^https?:\/\//i.test(url)) throw `Not allowed to open url ${url}`;
  });
  const store = new Store(fakeEngine(), { ...testHost, openUrl });
  render(
    <StoreContext.Provider value={store}>
      {texts.map((text, i) => (
        <Markdown key={i} text={text} />
      ))}
    </StoreContext.Provider>,
  );
  return { openUrl, store };
}

let scrolled: Element[];
let errors: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  scrolled = [];
  Element.prototype.scrollIntoView = function (this: Element) {
    scrolled.push(this);
  };
  errors = vi.spyOn(console, "error");
});
afterEach(() => {
  delete (Element.prototype as Partial<Element>).scrollIntoView;
  expect(errors).not.toHaveBeenCalled();
  errors.mockRestore();
});

describe("a link in Markdown", () => {
  it("to the web opens in the browser", async () => {
    const { openUrl } = show("See [the site](https://example.com/a) and [the old one](HTTP://example.com/b).");
    await userEvent.click(screen.getByRole("link", { name: "the site" }));
    await userEvent.click(screen.getByRole("link", { name: "the old one" }));
    expect(openUrl.mock.calls).toEqual([["https://example.com/a"], ["HTTP://example.com/b"]]);
  });

  it("to a file beside the workflow is its text, and opens nothing", async () => {
    const { openUrl, store } = show("Follow [the contract](CONTRACT.md), [the method](resources/method.md), [the parent](../foo.md), [mail](mailto:a@example.com) and [a file](file:///etc/hosts).");
    for (const [label, href] of [
      ["the contract", "CONTRACT.md"],
      ["the method", "resources/method.md"],
      ["the parent", "../foo.md"],
      ["mail", "mailto:a@example.com"],
    ]) {
      const text = screen.getByText(label);
      expect(text.tagName).toBe("SPAN");
      expect(text).toHaveAttribute("title", href);
      await userEvent.click(text);
    }
    // A target Markdown itself does not keep, as `file:`, leaves only the text.
    expect(screen.getByText(/and a file\./)).toBeInTheDocument();
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    expect(openUrl).not.toHaveBeenCalled();
    expect(store.get().error).toBeFalsy();
  });

  it("with no target is its text", () => {
    show("A [bare]() link.");
    expect(screen.getByText(/A bare link/)).toBeInTheDocument();
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
  });

  it("to a #fragment goes to its heading in the same block, and opens nothing", async () => {
    const workflow = "# Scope of work\nSee [the entries](#verification-entries) and [the amendment](#Revision-under-an-accepted-amendment).\n## Verification entries\nList them.\n## Revision under an accepted amendment\nRevise.\n";
    const other = "## Verification entries\nAnother block's.\n\n[Up](#verification-entries)\n";
    const { openUrl, store } = show(workflow, other);
    const [mine, theirs] = [...document.querySelectorAll(".md")];

    await userEvent.click(screen.getByRole("link", { name: "the entries" }));
    expect(scrolled).toEqual([mine.querySelector('[data-heading-slug="verification-entries"]')]);
    await userEvent.click(screen.getByRole("link", { name: "the amendment" }));
    expect(scrolled[1]).toBe(mine.querySelector('[data-heading-slug="revision-under-an-accepted-amendment"]'));
    await userEvent.click(screen.getByRole("link", { name: "Up" }));
    expect(scrolled[2]).toBe(theirs.querySelector('[data-heading-slug="verification-entries"]'));
    expect(scrolled[2]).not.toBe(scrolled[0]);

    // Headings carry no ids: two blocks with the same heading do not collide.
    expect(document.querySelectorAll("[id]")).toHaveLength(0);
    expect(openUrl).not.toHaveBeenCalled();
    expect(store.get().error).toBeFalsy();
  });

  it("to a footnote, and back, goes there in the same block, and opens nothing", async () => {
    const { openUrl, store } = show("First[^1].\n\n[^1]: The first note.", "Second[^1].\n\n[^1]: The second note.");
    const blocks = [...document.querySelectorAll(".md")];
    const references = screen.getAllByRole("link", { name: "1" });
    const backs = screen.getAllByRole("link", { name: "Back to reference 1" });

    for (const [i, block] of blocks.entries()) {
      await userEvent.click(references[i]);
      expect(scrolled.at(-1)).toBe(block.querySelector('li[data-fragment-target="user-content-fn-1"]'));
      expect(scrolled.at(-1)).toHaveTextContent(i === 0 ? "The first note." : "The second note.");
      await userEvent.click(backs[i]);
      expect(scrolled.at(-1)).toBe(references[i]);
      expect(block).toContainElement(references[i]);
    }
    expect(scrolled).toHaveLength(4);
    expect(new Set(scrolled).size).toBe(4);

    // Footnotes carry no ids, only each block's footnotes heading, its own.
    expect([...document.querySelectorAll("[id]")].map((e) => e.tagName)).toEqual(["H2", "H2"]);
    expect(openUrl).not.toHaveBeenCalled();
    expect(store.get().error).toBeFalsy();
  });

  it("to a footnote with a non-ASCII label goes there and back in the same block, named and described", async () => {
    const { openUrl, store } = show("First[^café].\n\n[^café]: The first note.", "Second[^café].\n\n[^café]: The second note.");
    const blocks = [...document.querySelectorAll(".md")];
    const references = screen.getAllByRole("link", { name: "1" });
    const backs = screen.getAllByRole("link", { name: "Back to reference 1" });
    expect(references).toHaveLength(2);
    expect(backs).toHaveLength(2);

    for (const [i, block] of blocks.entries()) {
      await userEvent.click(references[i]);
      expect(scrolled.at(-1)).toBe(block.querySelector('li[data-fragment-target="user-content-fn-caf%C3%A9"]'));
      expect(scrolled.at(-1)).toHaveTextContent(i === 0 ? "The first note." : "The second note.");
      await userEvent.click(backs[i]);
      expect(scrolled.at(-1)).toBe(references[i]);
      expect(block).toContainElement(references[i]);

      // The reference is described by its own block's footnotes heading.
      const label = document.getElementById(references[i].getAttribute("aria-describedby") ?? "");
      expect(label).toHaveTextContent("Footnotes");
      expect(block).toContainElement(label);
    }
    expect(scrolled).toHaveLength(4);
    expect(new Set(scrolled).size).toBe(4);

    const ids = [...document.querySelectorAll("[id]")].map((e) => e.id);
    expect(ids).toHaveLength(2);
    expect(new Set(ids).size).toBe(2);
    expect(openUrl).not.toHaveBeenCalled();
    expect(store.get().error).toBeFalsy();
  });

  it("to a footnote, and back, moves focus there in the same block", async () => {
    show("First[^1].\n\n[^1]: The first note.", "Second[^1].\n\n[^1]: The second note.");
    const blocks = [...document.querySelectorAll(".md")];
    const references = screen.getAllByRole("link", { name: "1" });
    const backs = screen.getAllByRole("link", { name: "Back to reference 1" });

    for (const [i, block] of blocks.entries()) {
      references[i].focus();
      await userEvent.keyboard("{Enter}");
      const note = block.querySelector('li[data-fragment-target="user-content-fn-1"]');
      expect(document.activeElement).toBe(note);
      expect((note as HTMLElement).tabIndex).toBe(-1);
      backs[i].focus();
      await userEvent.keyboard("{Enter}");
      expect(document.activeElement).toBe(references[i]);
      expect(block).toContainElement(references[i]);
    }
    // References and back links stay in the Tab order.
    expect([...references, ...backs].every((a) => a.tabIndex === 0 && !a.hasAttribute("tabindex"))).toBe(true);
  });

  it("to a #heading moves focus to it in the same block", async () => {
    show("# Scope\n[Down](#steps)\n## Steps\nDo them.\n", "## Steps\nAnother block's.\n");
    const [mine] = [...document.querySelectorAll(".md")];
    screen.getByRole("link", { name: "Down" }).focus();
    await userEvent.keyboard("{Enter}");
    const heading = mine.querySelector('[data-heading-slug="steps"]') as HTMLElement;
    expect(scrolled).toEqual([heading]);
    expect(document.activeElement).toBe(heading);
    expect(heading.tabIndex).toBe(-1);
  });

  it("to a footnote named as written goes before one named as decoded, and to the notes' heading, in its own block", async () => {
    const text = "A[^a] and B[^%61]. [All notes](#footnote-label)\n\n[^a]: Note a.\n[^%61]: Note percent-61.\n";
    show(text, text);
    const blocks = [...document.querySelectorAll(".md")];
    for (const [i, block] of blocks.entries()) {
      const [toA, toEncoded] = [...block.querySelectorAll<HTMLAnchorElement>("sup a")];
      toEncoded.focus();
      await userEvent.keyboard("{Enter}");
      expect(scrolled.at(-1)).toHaveTextContent("Note percent-61.");
      expect(document.activeElement).toBe(scrolled.at(-1));
      expect(block).toContainElement(document.activeElement as HTMLElement);
      toA.focus();
      await userEvent.keyboard("{Enter}");
      expect(scrolled.at(-1)).toHaveTextContent("Note a.");
      expect(document.activeElement).toBe(scrolled.at(-1));
      expect(block).toContainElement(document.activeElement as HTMLElement);

      const all = Array.from(block.querySelectorAll("a")).find((a) => a.textContent === "All notes")!;
      all.focus();
      await userEvent.keyboard("{Enter}");
      const label = block.querySelector("section h2") as HTMLElement;
      expect(label).toHaveTextContent("Footnotes");
      expect(scrolled.at(-1)).toBe(label);
      expect(document.activeElement).toBe(label);
      expect(label.tabIndex).toBe(-1);
      expect(label.getAttribute("data-fragment-target")).toBe("footnote-label");
      expect(blocks[i]).toContainElement(label);
      // Still the label each reference names.
      expect(label.id).toBe(toA.getAttribute("aria-describedby"));
    }
  });

  it("to a #fragment with no heading, or where elements cannot scroll, does nothing", async () => {
    delete (Element.prototype as Partial<Element>).scrollIntoView;
    const { openUrl } = show("# Here\n[Nowhere](#nowhere) and [here](#here)");
    await userEvent.click(screen.getByRole("link", { name: "Nowhere" }));
    await userEvent.click(screen.getByRole("link", { name: "here" }));
    expect(openUrl).not.toHaveBeenCalled();
    expect(location.hash).toBe("");
  });
});

describe("a heading's slug", () => {
  it("is GitHub's, a repeated one numbered", () => {
    expect(slug("Revision under an accepted amendment")).toBe("revision-under-an-accepted-amendment");
    expect(slug("Step 2: Price it (again)")).toBe("step-2-price-it-again");
    expect(slug("snake_case & more")).toBe("snake_case--more");
    show("# Steps\n## Steps\n## Steps\n## Steps-1\n");
    expect([...document.querySelectorAll("[data-heading-slug]")].map((h) => h.getAttribute("data-heading-slug"))).toEqual(["steps", "steps-1", "steps-2", "steps-1-1"]);
  });
});
