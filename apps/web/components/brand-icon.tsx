import { Tile } from "designos";
import { Server } from "lucide-react";
import type { SVGProps } from "react";
import {
  siDropbox,
  siFigma,
  siGithub,
  siGitlab,
  siGoogledrive,
  siGrafana,
  siJira,
  siLinear,
  siNotion,
  siPostgresql,
  siSentry,
} from "simple-icons";

type BrandIconData = {
  title: string;
  hex: string;
  path: string;
};

const HOST_ICONS: Record<string, BrandIconData> = {
  "github.com": siGithub,
  "githubcopilot.com": siGithub,
  "gitlab.com": siGitlab,
  "notion.com": siNotion,
  "notion.so": siNotion,
  "notion.site": siNotion,
  "linear.app": siLinear,
  "atlassian.com": siJira,
  "jira.com": siJira,
  "docs.google.com": siGoogledrive,
  "drive.google.com": siGoogledrive,
  "dropbox.com": siDropbox,
  "figma.com": siFigma,
  "grafana.com": siGrafana,
  "sentry.io": siSentry,
  "postgresql.org": siPostgresql,
};

export function brandIconFor(url: string): BrandIconData | undefined {
  let host: string | undefined;
  try {
    host = new URL(url).hostname.toLowerCase();
  } catch {
    return undefined;
  }
  for (const [suffix, icon] of Object.entries(HOST_ICONS)) {
    if (host === suffix || host.endsWith(`.${suffix}`)) return icon;
  }
  return undefined;
}

type BrandIconProps = SVGProps<SVGSVGElement> & {
  icon: BrandIconData;
};

export function BrandIcon({ icon, ...props }: BrandIconProps) {
  return (
    <svg
      viewBox="0 0 24 24"
      role="img"
      aria-label={icon.title}
      fill="currentColor"
      {...props}
    >
      <path d={icon.path} />
    </svg>
  );
}

/** The product's logo when the host is known, otherwise a plain server icon. */
export function ConnectionTile({ url }: { url: string }) {
  const brand = brandIconFor(url);
  return <Tile>{brand ? <BrandIcon icon={brand} /> : <Server aria-hidden />}</Tile>;
}
