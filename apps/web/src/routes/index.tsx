import { createFileRoute, useNavigate } from "@tanstack/react-router";
import type { SettingsTab } from "@/components/settings/settings-tabs";
import { TuulikWorkbench } from "@/components/workbench/tuulik-workbench";

export const Route = createFileRoute("/")({
  component: WorkbenchRoute,
});

function WorkbenchRoute() {
  const navigate = useNavigate();

  return (
    <TuulikWorkbench
      onNavigateToSettings={(tab: SettingsTab) => {
        void navigate({
          to: "/settings",
          search: { tab },
        });
      }}
    />
  );
}
