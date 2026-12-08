// Eleventy and its syntax-highlight plugin ship no type declarations.
declare module "@11ty/eleventy" {
  export const HtmlBasePlugin: unknown;
}
declare module "@11ty/eleventy-plugin-syntaxhighlight" {
  const plugin: unknown;
  export default plugin;
}
