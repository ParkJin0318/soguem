import type { Options } from "react-markdown";
import rehypeRaw from "rehype-raw";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";

interface HastNode {
  type: string;
  value?: string;
  children?: HastNode[];
}

const RAW_TAGS = new Set((defaultSchema.tagNames ?? []).filter((tag) => tag !== "input"));

const MARKUP = /<!--[\s\S]*?(?:-->|$)|<\/?([A-Za-z][A-Za-z0-9-]*)|<[!?]/g;

export function allowedHtml(value: string): string | undefined {
  let kept = 0;
  const html = value.replace(MARKUP, (markup: string, name: string | undefined) => {
    const allowed = markup.startsWith("<!--") || (name !== undefined && name === name.toLowerCase() && RAW_TAGS.has(name));
    if (!allowed) return `&lt;${markup.slice(1)}`;
    kept += 1;
    return markup;
  });
  return kept > 0 ? html : undefined;
}

function rehypeAllowedHtml() {
  return (tree: HastNode) => {
    walk(tree);
  };
}

function walk(node: HastNode): void {
  const children = node.children;
  if (children === undefined) return;
  children.forEach((child, index) => {
    if (child.type !== "raw") return walk(child);
    const html = allowedHtml(child.value ?? "");
    children[index] = html === undefined ? { ...child, type: "text" } : { ...child, value: html };
  });
}

export const htmlPlugins: NonNullable<Options["rehypePlugins"]> = [rehypeAllowedHtml, rehypeRaw, rehypeSanitize];
