import { Component, type ReactNode } from "react";

/** What shows when a page throws while drawing, instead of a blank screen: says so, and offers a reload and a way
 * back to the dishes. A plain link, not the router's, since the router may be what failed. */
export function ErrorPage() {
  return (
    <section className="error-page" role="alert">
      <h1>Something went wrong</h1>
      <p>This page couldn't be shown. Reload to try again.</p>
      <div className="error-actions">
        <button type="button" className="primary" onClick={() => window.location.reload()}>
          Reload
        </button>
        <a href="/">Back to all dishes</a>
      </div>
    </section>
  );
}

/** Catches a throw while drawing anything outside the pages (the session, the router itself) and shows the error
 * page. The router catches the pages' own. */
export class AppErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  /** Any throw below turns the app into the error page. */
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? <ErrorPage /> : this.props.children;
  }
}
