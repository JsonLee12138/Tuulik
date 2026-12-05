import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";
import { PROVIDER_QUICK_PRESETS, type ProviderPreset } from "./provider-presets";

export interface ProviderPresetGridProps {
  selectedPresetId: string | null;
  detectedProviderId: string | undefined;
  presetPriority: boolean;
  disabled: boolean;
  onSelectPreset: (preset: ProviderPreset) => void;
}

export function ProviderPresetGrid({
  selectedPresetId,
  detectedProviderId,
  presetPriority,
  disabled,
  onSelectPreset,
}: ProviderPresetGridProps) {
  const { t } = useTranslation("dialogs");

  const getPresetCopy = (preset: ProviderPreset) => {
    switch (preset.providerId) {
      case "gmail":
        return {
          title: t("addAccount.presets.items.gmail.title"),
          subtitle: t("addAccount.presets.items.gmail.subtitle"),
          badge: t("addAccount.presets.items.gmail.badge"),
        };
      case "outlook":
        return {
          title: t("addAccount.presets.items.outlook.title"),
          subtitle: t("addAccount.presets.items.outlook.subtitle"),
          badge: t("addAccount.presets.items.outlook.badge"),
        };
      case "qq":
        return {
          title: t("addAccount.presets.items.qq.title"),
          subtitle: t("addAccount.presets.items.qq.subtitle"),
          badge: t("addAccount.presets.items.qq.badge"),
        };
      case "netease_163":
        return {
          title: t("addAccount.presets.items.netease_163.title"),
          subtitle: t("addAccount.presets.items.netease_163.subtitle"),
          badge: t("addAccount.presets.items.netease_163.badge"),
        };
      case "icloud":
        return {
          title: t("addAccount.presets.items.icloud.title"),
          subtitle: t("addAccount.presets.items.icloud.subtitle"),
          badge: t("addAccount.presets.items.icloud.badge"),
        };
      case "custom":
        return {
          title: t("addAccount.presets.items.custom.title"),
          subtitle: t("addAccount.presets.items.custom.subtitle"),
          badge: t("addAccount.presets.items.custom.badge"),
        };
      default:
        return {
          title: preset.title,
          subtitle: preset.subtitle,
          badge: preset.badgeText,
        };
    }
  };

  return (
    <fieldset className="space-y-1.5">
      <legend className="text-xs font-medium text-foreground">
        {t("addAccount.presets.legend")}
      </legend>
      <div
        aria-label={t("addAccount.presets.gridAriaLabel")}
        className="grid grid-cols-2 gap-2 sm:grid-cols-3"
      >
        {PROVIDER_QUICK_PRESETS.map((preset) => {
          const isActive = presetPriority
            ? selectedPresetId === preset.providerId
            : selectedPresetId === preset.providerId ||
              detectedProviderId === preset.providerId ||
              (preset.providerId === "netease_163" &&
                Boolean(detectedProviderId?.startsWith("netease_")));
          const copy = getPresetCopy(preset);
          return (
            <button
              key={preset.providerId}
              type="button"
              aria-pressed={isActive}
              disabled={disabled}
              onClick={() => onSelectPreset(preset)}
              className={cn(
                "flex flex-col items-start gap-1 rounded-lg border p-2.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:opacity-50",
                isActive
                  ? "border-foreground bg-muted/65 text-foreground"
                  : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
              )}
            >
              <div className="flex w-full items-center justify-between gap-1">
                <span className="truncate text-xs font-semibold text-foreground">
                  {copy.title}
                </span>
                <Badge variant="outline" className="h-4 shrink-0 px-1 text-[9px]">
                  {copy.badge}
                </Badge>
              </div>
              <span className="line-clamp-1 text-[10px] text-muted-foreground">
                {copy.subtitle}
              </span>
            </button>
          );
        })}
      </div>
    </fieldset>
  );
}
