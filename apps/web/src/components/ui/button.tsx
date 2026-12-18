import { Button as ButtonPrimitive } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
import { Spinner } from "@/components/ui/spinner";
import { cn } from "@/lib/utils";
import styles from "./button.module.css";

const buttonVariants = cva(
  "group/button inline-flex shrink-0 items-center justify-center rounded-lg border border-transparent bg-clip-padding text-sm font-medium whitespace-nowrap transition-all outline-none select-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 active:not-aria-[haspopup]:translate-y-px disabled:pointer-events-none disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40 data-[loading=true]:data-[loading-placement=start]:[&_[data-icon=inline-start]]:hidden data-[loading=true]:data-[loading-placement=end]:[&_[data-icon=inline-end]]:hidden [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default: "bg-primary text-primary-foreground hover:bg-primary/90",
        outline: `relative ${styles.outlineSweep} [--_outline-base:var(--border)] dark:[--_outline-base:var(--input)] border-border/45 bg-background/60 text-foreground backdrop-blur-md hover:bg-background/75 hover:text-foreground aria-expanded:bg-background/75 aria-expanded:text-foreground dark:border-input/45 dark:bg-background/40 dark:hover:bg-background/55 dark:aria-expanded:bg-background/55`,
        control:
          "border-input bg-transparent font-normal text-foreground hover:bg-muted aria-expanded:bg-muted active:not-aria-[haspopup]:translate-y-0 dark:bg-input/30 dark:hover:bg-input/50 dark:aria-expanded:bg-input/50",
        secondary:
          "bg-secondary text-secondary-foreground hover:bg-[color-mix(in_oklch,var(--secondary),var(--foreground)_5%)] aria-expanded:bg-secondary aria-expanded:text-secondary-foreground",
        ghost:
          "text-foreground hover:bg-muted hover:text-foreground aria-expanded:bg-muted aria-expanded:text-foreground dark:hover:bg-muted/50",
        destructive:
          "bg-destructive/10 text-destructive hover:bg-destructive/20 focus-visible:border-destructive/40 focus-visible:ring-destructive/20 dark:bg-destructive/20 dark:hover:bg-destructive/30 dark:focus-visible:ring-destructive/40",
        link: "bg-clip-content text-primary [background-image:linear-gradient(currentColor,currentColor)] [background-origin:content-box] bg-no-repeat [background-position:0_calc(50%+0.62em)] rtl:[background-position:100%_calc(50%+0.62em)] [background-size:0%_1px] hover:[background-size:100%_1px] focus-visible:[background-size:100%_1px] disabled:hover:[background-size:0%_1px] transition-[color,opacity,background-size] duration-[350ms] ease-[cubic-bezier(0.22,1,0.36,1)]",
        plain:
          "bg-transparent text-muted-foreground hover:bg-transparent hover:text-foreground has-[[data-animated-hover=true]]:hover:text-muted-foreground active:text-foreground/70 has-[[data-animated-hover=true]]:active:text-foreground/70 focus-visible:text-foreground has-[[data-animated-hover=true]]:focus-visible:text-foreground",
      },
      size: {
        default:
          "h-8 gap-1.5 px-2.5 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
        xs: "h-6 gap-1 rounded-[min(var(--radius-md),10px)] px-2 text-xs in-data-[slot=button-group]:rounded-lg has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3",
        sm: "h-7 gap-1 rounded-[min(var(--radius-md),12px)] px-2.5 text-[0.8rem] in-data-[slot=button-group]:rounded-lg has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3.5",
        lg: "h-9 gap-1.5 px-2.5 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
        icon: "size-8",
        "icon-xs":
          "size-6 rounded-[min(var(--radius-md),10px)] in-data-[slot=button-group]:rounded-lg [&_svg:not([class*='size-'])]:size-3",
        "icon-sm":
          "size-7 rounded-[min(var(--radius-md),12px)] in-data-[slot=button-group]:rounded-lg",
        "icon-lg": "size-9",
      },
      radius: {
        default: "",
        full: "rounded-full",
        none: "rounded-none",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
      radius: "default",
    },
  },
);

/** Props accepted by the Jolio {@link Button} component. */
export type ButtonProps = ButtonPrimitive.Props &
  VariantProps<typeof buttonVariants> & {
    /** Renders a loading indicator, disables interaction, and marks `aria-busy="true"`. */
    loading?: boolean;
    /** Custom loading indicator node; defaults to `<Spinner />`. */
    loadingIcon?: React.ReactNode;
    /** Optional label shown instead of `children` while `loading` is `true`. */
    loadingText?: React.ReactNode;
    /** Placement of the loading indicator relative to button text (default: `"start"`). */
    loadingPlacement?: "start" | "end";
  };

/**
 * Accessible button primitive built on `@base-ui/react/button` with Jolio visual variants.
 */
function Button({
  className,
  variant = "default",
  size = "default",
  radius = "default",
  loading = false,
  loadingIcon,
  loadingText,
  loadingPlacement = "start",
  disabled,
  children,
  ...props
}: ButtonProps) {
  const isIconSize =
    size === "icon" || size === "icon-xs" || size === "icon-sm" || size === "icon-lg";

  const resolvedLoadingIcon = loadingIcon ?? <Spinner aria-hidden="true" role={undefined} />;

  return (
    <ButtonPrimitive
      data-slot="button"
      data-radius={radius}
      data-loading={loading ? "true" : undefined}
      data-loading-placement={loading ? loadingPlacement : undefined}
      aria-busy={loading || undefined}
      disabled={disabled || loading}
      className={cn(buttonVariants({ variant, size, radius, className }))}
      {...props}
    >
      {loading ? (
        isIconSize ? (
          resolvedLoadingIcon
        ) : (
          <>
            {loadingPlacement === "start" ? resolvedLoadingIcon : null}
            {loadingText ?? children}
            {loadingPlacement === "end" ? resolvedLoadingIcon : null}
          </>
        )
      ) : (
        children
      )}
    </ButtonPrimitive>
  );
}

export { Button, buttonVariants };
