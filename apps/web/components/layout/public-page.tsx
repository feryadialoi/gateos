import { cx } from "designos";
import Link from "next/link";
import { Wordmark } from "@/components/layout/wordmark";

/** Header for pages outside the app: landing and manual. */
export function PublicHeader({ width = "max-w-5xl", children }: { width?: string; children: React.ReactNode }) {
  return (
    <header className={cx("mx-auto w-full px-4 pt-3 lg:px-8", width)}>
      <div className="flex h-14 items-center justify-between rounded-full border border-line bg-surface pl-5 pr-2">
        <Link href="/" aria-label="GateOS home" className="rounded-full">
          <Wordmark size="sm" />
        </Link>
        {children}
      </div>
    </header>
  );
}
