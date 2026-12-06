import { memo, type MouseEvent, type ReactNode } from "react";
import ReactMarkdown, { type Components, type Options } from "react-markdown";
import remarkCjkFriendly from "remark-cjk-friendly";
import remarkGfm from "remark-gfm";
import { Code } from "./ui/text.tsx";
import { htmlPlugins } from "./markdown-html.ts";
import { t } from "../../../shared/i18n.ts";
import "./markdown.css";

export interface MarkdownProps {
  source: string;
  onLink?: (href: string, event: MouseEvent<HTMLAnchorElement>) => boolean;
  renderCode?: (code: string, language: string | undefined) => ReactNode;
  renderImage?: (image: { src: string; alt: string; title?: string }) => ReactNode | undefined;
  renderInlineCode?: (text: string) => ReactNode | undefined;
  fadeIn?: boolean;
}

const plugins: NonNullable<Options["remarkPlugins"]> = [[remarkGfm, { singleTilde: false }], remarkCjkFriendly];

const rehypeOptions: NonNullable<Options["remarkRehypeOptions"]> = {
  clobberPrefix: "",
  footnoteLabel: t("Footnotes"),
  footnoteBackLabel: (reference, rereference) => {
    const at = `${reference + 1}${rereference > 1 ? `-${rereference}` : ""}`;
    return t("Back to reference {at}", { at });
  },
};

interface HastNode {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
}

const WHOLE = new Set(["code", "pre", "svg", "math"]);

function fadeWords() {
  const wrap = (node: HastNode): void => {
    if (node.children === undefined) return;
    node.children = node.children.flatMap((child): HastNode[] => {
      if (child.type === "text" && child.value !== undefined && child.value.trim() !== "") {
        return (child.value.match(/\s+|\S+\s*/g) ?? []).map((part) => part.trim() === ""
          ? { type: "text", value: part }
          : { type: "element", tagName: "span", properties: { className: ["md-word"] }, children: [{ type: "text", value: part }] });
      }
      if (child.type === "element" && !WHOLE.has(child.tagName ?? "")) wrap(child);
      return [child];
    });
  };
  return (tree: HastNode): void => wrap(tree);
}

function scrollToFragment(from: HTMLElement, fragment: string): void {
  const root = from.closest(".markdown");
  const target = [`user-content-${fragment}`, fragment]
    .map((id) => root?.querySelector(`[id="${CSS.escape(id)}"]`))
    .find((element) => element != null);
  target?.scrollIntoView({ block: "center" });
}

const fadingPlugins: NonNullable<Options["rehypePlugins"]> = [...htmlPlugins, fadeWords];

export const Markdown = memo(function Markdown({ source, onLink, renderCode, renderImage, renderInlineCode, fadeIn }: MarkdownProps) {
  const components: Components = {
    img({ src, alt, title }) {
      const custom = typeof src === "string" && renderImage !== undefined
        ? renderImage({ src, alt: alt ?? "", ...(typeof title === "string" ? { title } : {}) })
        : undefined;
      return custom === undefined ? <img src={src} alt={alt} title={title} /> : <>{custom}</>;
    },
    a({ node: _node, href, children, ...rest }) {
      const inDocument = href?.startsWith("#") === true;
      return (
        <a
          {...rest}
          href={href}
          onClick={(event) => {
            if (href === undefined) return;
            if (onLink?.(href, event)) event.preventDefault();
            else if (href.startsWith("#")) {
              event.preventDefault();
              scrollToFragment(event.currentTarget, href.slice(1));
            }
          }}
          {...(inDocument ? {} : { target: "_blank", rel: "noreferrer" })}
        >
          {children}
        </a>
      );
    },
    pre({ children }) {
      return <>{children}</>;
    },
    code({ className, children }) {
      const text = String(children ?? "");
      const language = /language-(\S+)/.exec(className ?? "")?.[1];
      if (language === undefined && !text.includes("\n")) {
        const custom = renderInlineCode?.(text);
        return custom === undefined ? <Code className="md-inline-code">{children}</Code> : <>{custom}</>;
      }
      const body = text.replace(/\n$/, "");
      return renderCode ? <>{renderCode(body, language)}</> : <pre className="md-code selectable"><code>{body}</code></pre>;
    },
  };
  return (
    <div className="markdown selectable">
      <ReactMarkdown
        remarkPlugins={plugins} remarkRehypeOptions={rehypeOptions} rehypePlugins={fadeIn === true ? fadingPlugins : htmlPlugins} components={components}
      >{source}</ReactMarkdown>
    </div>
  );
});
