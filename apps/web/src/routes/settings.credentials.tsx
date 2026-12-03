import { Link, createFileRoute } from "@tanstack/react-router";
import { ArrowLeftIcon, KeyRoundIcon, MoonIcon, SunIcon } from "lucide-react";
import { CredentialsPanel } from "@/components/settings/credentials-panel";
import { Button, buttonVariants } from "@/components/ui/button";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";

export const Route = createFileRoute("/settings/credentials")({
  component: SettingsCredentialsRoute,
});

function SettingsCredentialsRoute() {
  const { resolvedTheme, toggleTheme } = useTheme();

  return (
    <div className="flex h-svh w-full flex-col overflow-hidden bg-background text-foreground">
      <header className="flex shrink-0 items-center justify-between gap-3 border-b border-border bg-sidebar px-4 py-3 sm:px-6">
        <div className="flex min-w-0 items-center gap-3">
          <Link
            to="/"
            className={cn(
              buttonVariants({ variant: "ghost", size: "sm" }),
              "shrink-0 gap-1.5",
            )}
          >
            <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
            返回工作台
          </Link>
          <div className="flex min-w-0 items-center gap-2">
            <KeyRoundIcon className="size-4 shrink-0 text-foreground" aria-hidden="true" />
            <h1 className="truncate text-sm font-semibold tracking-tight">
              设置 · 凭据管理
            </h1>
          </div>
        </div>

        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-label={resolvedTheme === "dark" ? "切换为浅色主题" : "切换为深色主题"}
          onClick={toggleTheme}
        >
          {resolvedTheme === "dark" ? (
            <SunIcon className="size-3.5" aria-hidden="true" />
          ) : (
            <MoonIcon className="size-3.5" aria-hidden="true" />
          )}
        </Button>
      </header>

      <main className="min-h-0 flex-1 overflow-y-auto px-4 py-6 sm:px-6">
        <div className="mx-auto w-full max-w-3xl">
          <CredentialsPanel />
        </div>
      </main>
    </div>
  );
}
