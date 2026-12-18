import { useId } from "react";
import type * as React from "react";
import { handleRadioGroupKeyDown } from "@/lib/radiogroup-key";
import { cn } from "@/lib/utils";

export interface ProviderRadioOption<T extends string> {
  value: T;
  label: string;
  description?: string;
}

export interface ProviderRadioGroupProps<T extends string> {
  label: string;
  ariaLabel: string;
  value: T;
  options: ReadonlyArray<ProviderRadioOption<T>>;
  columnsClassName?: string;
  disabled?: boolean;
  onChange: (value: T) => void;
}

export function ProviderRadioGroup<T extends string>({
  label,
  ariaLabel,
  value,
  options,
  columnsClassName,
  disabled = false,
  onChange,
}: ProviderRadioGroupProps<T>): React.JSX.Element {
  const baseId = useId();
  const currentIndex = options.findIndex((option) => option.value === value);
  const optionValues = options.map((option) => option.value);

  return (
    <div className="space-y-1.5">
      <span className="block text-xs font-medium text-foreground">{label}</span>
      <div
        role="radiogroup"
        aria-label={ariaLabel}
        aria-disabled={disabled || undefined}
        onKeyDown={(event) => {
          if (disabled) {
            return;
          }
          handleRadioGroupKeyDown(event, optionValues, currentIndex, onChange);
        }}
        className={cn("grid gap-2", columnsClassName)}
      >
        {options.map((option, index) => {
          const selected = option.value === value;
          const isTabStop =
            !disabled && (selected || (currentIndex === -1 && index === 0));
          const titleId = `${baseId}-option-${option.value}-title`;
          const descId = `${baseId}-option-${option.value}-desc`;

          return (
            <button
              key={option.value}
              type="button"
              role="radio"
              aria-checked={selected}
              aria-labelledby={titleId}
              aria-describedby={option.description ? descId : undefined}
              disabled={disabled}
              tabIndex={isTabStop ? 0 : -1}
              onClick={() => onChange(option.value)}
              className={cn(
                "flex items-start gap-2.5 rounded-lg border px-3 py-2.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50",
                selected
                  ? "border-primary/60 bg-primary/5 shadow-2xs"
                  : "border-border bg-background hover:border-foreground/25 hover:bg-muted/40",
              )}
            >
              <span
                aria-hidden="true"
                className={cn(
                  "mt-0.5 flex size-3.5 shrink-0 items-center justify-center rounded-full border transition-colors",
                  selected
                    ? "border-primary bg-primary"
                    : "border-muted-foreground/45 bg-background",
                )}
              >
                {selected && (
                  <span className="size-1.5 rounded-full bg-primary-foreground" />
                )}
              </span>
              <span className="min-w-0 flex-1 space-y-0.5">
                <span
                  id={titleId}
                  className="block text-xs leading-tight font-medium text-foreground"
                >
                  {option.label}
                </span>
                {option.description && (
                  <span
                    id={descId}
                    className="block text-[11px] leading-snug text-muted-foreground"
                  >
                    {option.description}
                  </span>
                )}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
