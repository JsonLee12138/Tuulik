import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { SettingsPage } from "@/components/settings/settings-page";
import { parseSettingsTab, type SettingsTab } from "@/components/settings/settings-tabs";
import type { DataRecord } from "@/lib/utils";

export interface SettingsRouteSearch {
  tab: SettingsTab;
}

export const Route = createFileRoute("/settings")({
  validateSearch: (search: DataRecord): SettingsRouteSearch => ({
    tab: parseSettingsTab(search.tab),
  }),
  component: SettingsRoute,
});

function SettingsRoute() {
  const { tab } = Route.useSearch();
  const navigate = useNavigate();

  return (
    <SettingsPage
      activeTab={tab}
      onTabChange={(nextTab) => {
        void navigate({
          to: "/settings",
          search: { tab: nextTab },
          replace: true,
        });
      }}
      onReturnToInbox={() => {
        void navigate({ to: "/" });
      }}
    />
  );
}
