import { QueryClient } from "@tanstack/react-query";
import {
  Outlet,
  RouterProvider,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { SettingsCredentialsPage } from "@/components/settings/settings-credentials-page";
import { Route as SettingsCredentialsRoute } from "@/routes/settings.credentials";

function createTestSettingsRouter(initialEntry = "/settings/credentials") {
  const rootRoute = createRootRoute({
    component: () => <Outlet />,
  });

  const indexRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/",
    component: () => <main>工作台首页占位</main>,
  });

  const credentialsRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "/settings/credentials",
    component: SettingsCredentialsPage,
  });

  const routeTree = rootRoute.addChildren([indexRoute, credentialsRoute]);
  return createRouter({
    routeTree,
    history: createMemoryHistory({ initialEntries: [initialEntry] }),
  });
}

describe("/settings/credentials standalone route", () => {
  it("binds /settings/credentials route, enforces h1 -> h2 hierarchy, and navigates back to /", async () => {
    expect(SettingsCredentialsRoute.options.component).toBeTypeOf("function");

    const user = userEvent.setup();
    const router = createTestSettingsRouter("/settings/credentials");
    const queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: false, gcTime: 0 },
      },
    });

    render(
      <AppProviders
        queryClient={queryClient}
        transport={new BrowserMockTransport()}
        defaultThemePreference="light"
      >
        <RouterProvider router={router} />
      </AppProviders>,
    );

    expect(
      await screen.findByRole("heading", { level: 1, name: "设置 · 凭据管理" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 2, name: "已配置凭据" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { level: 2, name: "新增加密凭据" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("heading", { level: 3 })).not.toBeInTheDocument();
    expect(await screen.findByText("个人主邮箱 OAuth 令牌")).toBeInTheDocument();

    // Clicking "返回工作台" navigates cleanly back to "/"
    await user.click(screen.getByRole("link", { name: "返回工作台" }));
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/");
    });
    expect(await screen.findByText("工作台首页占位")).toBeInTheDocument();
  });
});
