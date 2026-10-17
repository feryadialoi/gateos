import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1.5 rounded-md border px-2 py-0.5 text-[11px] font-medium leading-5 whitespace-nowrap",
  {
    variants: {
      variant: {
        default: "border-line bg-raised text-muted",
        outline: "border-line bg-transparent text-fg",
        success: "border-transparent bg-transparent text-success",
        warning: "border-transparent bg-transparent text-warning",
        danger: "border-transparent bg-transparent text-danger",
        info: "border-accent/25 bg-accent-soft text-accent",
        muted: "border-transparent bg-raised text-subtle",
      },
    },
    defaultVariants: { variant: "default" },
  },
);

export function Badge({
  className,
  variant,
  ...props
}: React.HTMLAttributes<HTMLSpanElement> & VariantProps<typeof badgeVariants>) {
  return <span className={cn(badgeVariants({ variant }), className)} {...props} />;
}
