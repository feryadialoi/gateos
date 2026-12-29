/**
 * TanStack Query hooks over lib/api/client. All server state lives here.
 */
import {
  keepPreviousData,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { api } from "@/lib/api/client";
import type { ConnectionInput, GatewaySettings } from "@/lib/api/types";

export const qk = {
  me: ["me"] as const,
  connections: ["connections"] as const,
  connection: (id: string) => ["connections", id] as const,
  capabilities: (id: string) => ["connections", id, "capabilities"] as const,
  gatewayCredentials: ["gateway-credentials"] as const,
  connectedApps: ["connected-apps"] as const,
  gatewaySettings: ["gateway-settings"] as const,
  tools: ["tools"] as const,
  activity: ["activity"] as const,
};

export function useMe() {
  return useQuery({ queryKey: qk.me, queryFn: api.getMe });
}

/** GateOS on the user's own computer: one user, no sign-in and no tokens (ADR-0012). */
export function useStandalone() {
  return useMe().data?.standalone ?? false;
}

export function useConnections() {
  return useQuery({ queryKey: qk.connections, queryFn: api.listConnections });
}

export function useConnection(id: string) {
  return useQuery({
    queryKey: qk.connection(id),
    queryFn: () => api.getConnection(id),
    enabled: Boolean(id),
  });
}

export function useCapabilities(id: string) {
  return useQuery({
    queryKey: qk.capabilities(id),
    queryFn: () => api.getConnectionCapabilities(id),
    enabled: Boolean(id),
  });
}

export function useGatewayCredentials() {
  return useQuery({
    queryKey: qk.gatewayCredentials,
    queryFn: api.listGatewayCredentials,
  });
}

export function useGatewaySettings() {
  return useQuery({ queryKey: qk.gatewaySettings, queryFn: api.getGatewaySettings });
}

export function useUpdateGatewaySettings() {
  const invalidate = useInvalidate();
  return useMutation({
    mutationFn: (input: GatewaySettings) => api.updateGatewaySettings(input),
    onSuccess: () => invalidate(qk.gatewaySettings, qk.activity),
  });
}

export function useTools() {
  return useQuery({ queryKey: qk.tools, queryFn: api.listTools });
}

export function useActivity({ limit = 20 }: { limit?: number } = {}) {
  return useInfiniteQuery({
    queryKey: [...qk.activity, limit],
    queryFn: ({ pageParam }) => api.listActivity({ limit, cursor: pageParam }),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next_cursor,
    placeholderData: keepPreviousData,
  });
}

/* --- mutations ---------------------------------------------------------- */

export function useInvalidate() {
  const cx = useQueryClient();
  return (...keys: readonly (readonly unknown[])[]) =>
    keys.forEach((key) => cx.invalidateQueries({ queryKey: key }));
}

export function useConnectionMutations(id?: string) {
  const invalidate = useInvalidate();
  const afterWrite = () =>
    invalidate(qk.connections, ...(id ? [qk.connection(id), qk.capabilities(id)] : []), qk.tools, qk.activity);

  const refresh = useMutation({
    mutationFn: (cid: string) => api.refreshConnection(cid),
    onSuccess: (_data, cid) => invalidate(qk.capabilities(cid), qk.tools, qk.activity),
  });

  const test = useMutation({
    mutationFn: (cid: string) => api.testConnection(cid),
    onSuccess: () => invalidate(qk.connections, qk.connection(id ?? ""), qk.activity),
  });

  const create = useMutation({
    mutationFn: (input: ConnectionInput) => api.createConnection(input),
    onSuccess: () => invalidate(qk.connections, qk.activity),
  });

  const update = useMutation({
    mutationFn: (input: ConnectionInput) => {
      if (!id) return Promise.reject(new Error("connection id missing"));
      return api.updateConnection(id, input);
    },
    onSuccess: () => afterWrite(),
  });

  const remove = useMutation({
    mutationFn: (cid: string) => api.deleteConnection(cid),
    onSuccess: () => invalidate(qk.connections, qk.tools, qk.activity),
  });

  const enable = useMutation({
    mutationFn: (cid: string) => api.enableConnection(cid),
    onSuccess: () => invalidate(qk.connections, qk.tools, qk.activity),
  });

  const disable = useMutation({
    mutationFn: (cid: string) => api.disableConnection(cid),
    onSuccess: () => invalidate(qk.connections, qk.tools, qk.activity),
  });

  return { create, update, remove, enable, disable, test, refresh };
}

export function useGatewayMutations() {
  const invalidate = useInvalidate();
  const create = useMutation({
    mutationFn: (input: { name: string; expires_at?: string | null }) =>
      api.createGatewayCredential(input),
    onSuccess: () => invalidate(qk.gatewayCredentials, qk.activity),
  });
  const revoke = useMutation({
    mutationFn: (id: string) => api.revokeGatewayCredential(id),
    onSuccess: () => invalidate(qk.gatewayCredentials, qk.activity),
  });
  return { create, revoke };
}

/* ------------------------------------------------------------------------
 * Connected apps (downstream OAuth SSO grants)
 * ------------------------------------------------------------------------ */
export function useConnectedApps() {
  return useQuery({
    queryKey: qk.connectedApps,
    queryFn: () => api.listConnectedApps(),
    staleTime: 60_000,
  });
}

export function useRevokeConnectedApp() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api.revokeConnectedApp(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: qk.connectedApps });
     },
   });
}

