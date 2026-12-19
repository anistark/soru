// The site's markdown: heading anchors (a link icon that copies the section's address), ```console blocks as terminal sessions, and external
// links in a new tab.
import markdownIt from "markdown-it";
import anchor from "markdown-it-anchor";

import { slugify } from "./html.ts";
import { icons } from "./icons.ts";
import { terminal } from "./terminal.ts";

export function markdown() {
  const md = markdownIt({ html: true, linkify: true }).use(anchor, {
    slugify,
    level: [2, 3],
    permalink: anchor.permalink.linkInsideHeader({
      symbol: icons.link,
      placement: "after",
      class: "anchor",
      ariaHidden: true,
      renderAttrs: () => ({ "data-tip": "Copy a link to this section" }),
    }),
  });

  const fence = md.renderer.rules.fence!;
  md.renderer.rules.fence = (tokens, idx, options, env, self) =>
    tokens[idx].info.trim() === "console"
      ? terminal(tokens[idx].content)
      : fence(tokens, idx, options, env, self);

  const link = md.renderer.rules.link_open ?? ((t, i, o, _e, s) => s.renderToken(t, i, o));
  md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
    if (/^https?:\/\//.test(String(tokens[idx].attrGet("href") ?? ""))) {
      tokens[idx].attrSet("target", "_blank");
      tokens[idx].attrSet("rel", "noopener");
    }
    return link(tokens, idx, options, env, self);
  };
  return md;
}
