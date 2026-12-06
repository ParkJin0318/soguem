import { createContext, useContext, type ReactNode } from "react";

export const ShellLeading = createContext<ReactNode>(null);

export function PageHeader({ title, sub, trailing, bare = false }: {
  title?: ReactNode;
  sub?: ReactNode;
  trailing?: ReactNode;
  bare?: boolean;
}) {
  const leading = useContext(ShellLeading);
  if (bare) {
    return leading === null ? <div className="page-head-space" aria-hidden="true" /> : <header className="page-head bare chrome">{leading}</header>;
  }
  return (
    <header className="page-head chrome">
      {leading}
      <div className="page-heading">
        <h1 className="page-title">{title}</h1>
        {sub !== undefined ? <div className="page-sub">{sub}</div> : null}
      </div>
      {trailing !== undefined ? <div className="page-tools">{trailing}</div> : null}
    </header>
  );
}
