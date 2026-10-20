import { cookies } from "next/headers";
import { redirect } from "next/navigation";

/**
 * Request-time gate for the landing page: a valid session turns `/` into a
 * redirect to the dashboard, preserving the old root behavior. Anything
 * else — no cookie, expired session, backend unreachable — falls through
 * to the landing page. Reads cookies(), so it must stream behind a
 * <Suspense> boundary under cacheComponents.
 */
export async function SignedInRedirect() {
  const cookieHeader = (await cookies()).toString();
  if (!cookieHeader) return null;

  const backend =
    process.env.NEXT_PUBLIC_API_PROXY_HOST ?? "http://127.0.0.1:8180";
  let signedIn = false;
  try {
    const res = await fetch(`${backend}/api/v1/me`, {
      headers: { cookie: cookieHeader },
      cache: "no-store",
      signal: AbortSignal.timeout(1500),
    });
    signedIn = res.ok;
  } catch {
    // Backend unreachable or timed out — show the landing page.
  }

  if (signedIn) redirect("/dashboard");
  return null;
}
