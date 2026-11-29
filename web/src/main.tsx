// The web app's entry point: its pages and their paths, the providers every page needs, and the service worker
// that keeps the app opening without a signal.
import { QueryClientProvider } from "@tanstack/react-query";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter, RouterProvider } from "react-router";
import { Layout } from "./components/Layout";
import { SearchPage } from "./pages/SearchPage";
import { DishPage } from "./pages/DishPage";
import { CardPage } from "./pages/CardPage";
import { ImportPage } from "./pages/ImportPage";
import { EditorPage } from "./pages/EditorPage";
import { NotFound } from "./pages/NotFound";
import { AppErrorBoundary, ErrorPage } from "./pages/ErrorPage";
import { LoginPage } from "./pages/LoginPage";
import { SetupPage } from "./pages/SetupPage";
import { AccountPage } from "./pages/AccountPage";
import { PlanPage } from "./pages/PlanPage";
import { ShoppingPage } from "./pages/ShoppingPage";
import { ReviewPage } from "./pages/ReviewPage";
import { KitchenCook, KitchenFrame, KitchenPlan } from "./pages/KitchenPage";
import { queryClient } from "./api/query";
import { SessionProvider } from "./session";
import { buildName, loadedFiles } from "./build";
import "./styles.css";

/** Every page and its path, inside the shared layout; anything else is "Nothing here". Kitchen mode has a frame of
 * its own, without the top bar. A page that throws while drawing shows the error page inside the layout, so the top
 * bar still leads elsewhere; the layout throwing shows it alone. */
const router = createBrowserRouter([
  {
    element: <Layout />,
    errorElement: <ErrorPage />,
    children: [
      {
        errorElement: <ErrorPage />,
        children: [
          { path: "/", element: <SearchPage /> },
          { path: "/dishes/:slug", element: <DishPage /> },
          { path: "/dishes/:slug/card", element: <CardPage /> },
          { path: "/import", element: <ImportPage /> },
          { path: "/recipes/new", element: <EditorPage /> },
          { path: "/recipes/:id/edit", element: <EditorPage /> },
          { path: "/plan", element: <PlanPage /> },
          { path: "/shopping", element: <ShoppingPage /> },
          { path: "/login", element: <LoginPage /> },
          { path: "/setup", element: <SetupPage /> },
          { path: "/account", element: <AccountPage /> },
          { path: "/review", element: <ReviewPage /> },
          {
            path: "/kitchen",
            element: <KitchenFrame />,
            children: [
              { index: true, element: <KitchenPlan /> },
              { path: ":variant", element: <KitchenCook /> },
            ],
          },
          { path: "*", element: <NotFound /> },
        ],
      },
    ],
  },
]);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <AppErrorBoundary>
      <QueryClientProvider client={queryClient}>
        <SessionProvider>
          <RouterProvider router={router} />
        </SessionProvider>
      </QueryClientProvider>
    </AppErrorBoundary>
  </StrictMode>,
);

if ("serviceWorker" in navigator && import.meta.env.PROD) {
  // Named for this build, so a new build installs a new worker, which drops the last build's files.
  const worker = `/sw.js?build=${buildName(loadedFiles(document))}`;
  window.addEventListener("load", () => navigator.serviceWorker.register(worker).catch(() => {}));
}
