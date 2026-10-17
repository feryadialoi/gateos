import * as React from "react";
import { cva } from "class-variance-authority";
import { cn } from "@/lib/utils";

const labelVariants = cva(
  "text-[13px] font-medium text-fg peer-disabled:cursor-not-allowed peer-disabled:opacity-60 select-none",
);

export function Label({
  className,
  ...props
}: React.LabelHTMLAttributes<HTMLLabelElement>) {
  return <label className={cn(labelVariants(), className)} {...props} />;
}
