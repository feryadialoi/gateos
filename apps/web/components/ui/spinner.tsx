import { LoaderCircle } from "lucide-react";
import { cn } from "@/lib/utils";

export function Spinner({ className }: { className?: string }) {
  return (
    <LoaderCircle
      aria-label="Loading"
      className={cn("size-4 animate-spin text-subtle", className)}
    />
  );
}

export function PageSpinner({ label = "Loading" }: { label?: string }) {
  return (
    <div
      className="flex min-h-48 w-full flex-col items-center justify-center gap-3 text-muted"
      role="status"
      aria-live="polite"
    >
      <Spinner className="size-6" />
      <span className="sr-only">{label}</span>
    </div>
  );
}
