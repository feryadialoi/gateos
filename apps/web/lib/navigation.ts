// Shared navigation helpers for entry points into the new-connection wizard.

/**
 * Re-entering /connections/new must restart the wizard: a same-route
 * navigation never remounts its client state. When the user is already on the
 * page, return a URL carrying a `fresh` epoch that keys the wizard remount;
 * null means the ordinary link navigation handles it.
 */
export function freshNewConnectionHref(pathname: string): string | null {
  if (pathname !== "/connections/new") return null;
  return `/connections/new?fresh=${Date.now().toString(36)}`;
}
