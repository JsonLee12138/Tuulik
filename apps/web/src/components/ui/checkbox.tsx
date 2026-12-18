"use client";

import * as React from "react";
import { Checkbox as CheckboxPrimitive } from "@animate-ui/react/primitives/base-ui/checkbox";
import { CheckIcon, MinusIcon } from "lucide-react";
import { cn } from "@/lib/utils";

export interface CheckboxProps extends CheckboxPrimitive.Root.Props {
  /** Optional label rendered beside the checkbox and wired via `htmlFor`. */
  label?: React.ReactNode;
  /** Additional classes applied to the label element when `label` is provided. */
  labelClassName?: string;
  /** Additional classes applied to the outer container when `label` is provided. */
  wrapperClassName?: string;
}

function Checkbox({
  id,
  className,
  label,
  labelClassName,
  wrapperClassName,
  ...props
}: CheckboxProps) {
  const generatedId = React.useId();
  const hasLabel = label !== undefined && label !== null && label !== false;
  const resolvedId = id ?? (hasLabel ? generatedId : undefined);

  const control = (
    <CheckboxPrimitive.Root
      id={resolvedId}
      data-slot="checkbox"
      className={cn(
        "group/checkbox peer relative flex size-4 shrink-0 items-center justify-center rounded-[4px] border border-input transition-colors outline-none group-has-disabled/field:opacity-50 group-has-[:focus-visible]/field-label:ring-0 group-has-[:focus-visible]/field-label:not-data-checked:border-input after:absolute after:-inset-x-3 after:-inset-y-2 focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 aria-invalid:aria-checked:border-primary dark:bg-input/30 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40 data-checked:border-primary data-checked:bg-primary data-checked:text-primary-foreground data-indeterminate:border-primary data-indeterminate:bg-primary data-indeterminate:text-primary-foreground group-has-[:focus-visible]/field-label:data-checked:border-primary dark:data-checked:bg-primary dark:data-indeterminate:border-primary dark:data-indeterminate:bg-primary",
        className,
      )}
      {...props}
    >
      <CheckboxPrimitive.Indicator
        data-slot="checkbox-indicator"
        className="grid place-content-center text-current transition-none [&>svg]:size-3.5"
      >
        <CheckIcon aria-hidden="true" className="group-data-indeterminate/checkbox:hidden" />
        <MinusIcon aria-hidden="true" className="hidden group-data-indeterminate/checkbox:block" />
      </CheckboxPrimitive.Indicator>
    </CheckboxPrimitive.Root>
  );

  if (!hasLabel) {
    return control;
  }

  return (
    <div
      data-slot="checkbox-field"
      className={cn("inline-flex items-center gap-2", wrapperClassName)}
    >
      {control}
      <label
        htmlFor={resolvedId}
        className={cn(
          "cursor-pointer text-sm leading-none font-normal select-none peer-aria-disabled:cursor-not-allowed peer-aria-disabled:opacity-50 peer-data-disabled:cursor-not-allowed peer-data-disabled:opacity-50",
          labelClassName,
        )}
      >
        {label}
      </label>
    </div>
  );
}

export { Checkbox };
