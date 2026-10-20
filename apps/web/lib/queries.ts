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
import type { ConnectionInput } from "@/lib/api/types";

export const qk = {
  me: ["me"] as const,
  connections: ["connections"] as const,
  connection: (id: string) => ["connections", id] as const,
  capabilities: (id: string) => ["connections", id, "capabilities"] as const,
  gatewayCredentials: ["gateway-credentials"] as const,
  connectedApps: ["connected-apps"] as const,
  tools: ["tools"] as const,
  activity: ["activity"] as const,
  virtualServers: ["virtual-servers"] as const,
  virtualServer: (id: string) => ["virtual-servers", id] as const,
  virtualMappings: (id: string) => ["virtual-servers", id, "mappings"] as const,
  virtualEligible: (id: string, connectionId?: string, search?: string) =>
    ["virtual-servers", id, "eligible", connectionId ?? "", search ?? ""] as const,
  virtualCredentials: (id: string) =>
    ["virtual-servers", id, "credentials"] as const,
  virtualHealth: (id: string) => ["virtual-servers", id, "health"] as const,
  virtualActivity: (id: string) =>
    ["virtual-servers", id, "activity"] as const,
};

export function useMe() {
  return useQuery({ queryKey: qk.me, queryFn: api.getMe });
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

/* ------------------------------------------------------------------------
 * Virtual MCP servers (ADR-0007)
 * ------------------------------------------------------------------------ */

export function useVirtualServers() {
  return useQuery({
    queryKey: qk.virtualServers,
    queryFn: api.listVirtualServers,
  });
}

export function useVirtualServer(id: string) {
  return useQuery({
    queryKey: qk.virtualServer(id),
    queryFn: () => api.getVirtualServer(id),
    enabled: Boolean(id),
  });
}

export function useVirtualMappings(id: string) {
  return useQuery({
    queryKey: qk.virtualMappings(id),
    queryFn: () => api.listVirtualMappings(id),
    enabled: Boolean(id),
  });
}

export function useEligibleCapabilities(
  id: string,
  filters: { connectionId?: string; search?: string } = {},
) {
  return useQuery({
    queryKey: qk.virtualEligible(id, filters.connectionId, filters.search),
    queryFn: () =>
      api.listEligibleCapabilities(id, {
        connection_id: filters.connectionId,
        search: filters.search,
      }),
    enabled: Boolean(id),
  });
}

export function useVirtualCredentials(id: string) {
  return useQuery({
    queryKey: qk.virtualCredentials(id),
    queryFn: () => api.listVirtualCredentials(id),
    enabled: Boolean(id),
  });
}

export function useVirtualHealth(id: string) {
  return useQuery({
    queryKey: qk.virtualHealth(id),
    queryFn: () => api.getVirtualServerHealth(id),
    enabled: Boolean(id),
  });
}

/**
 * Per-server activity is the existing paginated audit feed filtered to this
 * server (server lifecycle events use resource_id; mapping events carry
 * detail.virtual_server_id). No extra endpoint until volume justifies one.
 */
export function useVirtualActivity(id: string) {
  return useQuery({
    queryKey: qk.virtualActivity(id),
    queryFn: async () => {
      const page = await api.listActivity({ limit: 100 });
      return page.items.filter(
        (event) =>
          event.resource_id === id ||
          (event.detail as { virtual_server_id?: string } | undefined)
            ?.virtual_server_id === id,
      );
    },
    enabled: Boolean(id),
  });
}

export function useVirtualServerMutations(id?: string) {
  const invalidate = useInvalidate();
  const afterWrite = () =>
    invalidate(
      qk.virtualServers,
      ...(id
        ? [
            qk.virtualServer(id),
            qk.virtualMappings(id),
            qk.virtualCredentials(id),
            qk.virtualHealth(id),
            qk.virtualActivity(id),
          ]
        : []),
      qk.activity,
    );

  const create = useMutation({
    mutationFn: api.createVirtualServer,
    onSuccess: () => invalidate(qk.virtualServers, qk.activity),
  });

  const update = useMutation({
    mutationFn: (input: {
      version: number;
      name?: string | null;
      description?: string | null;
      slug?: string | null;
    }) => {
      if (!id) return Promise.reject(new Error("virtual server id missing"));
      const { version, ...body } = input;
      return api.updateVirtualServer(id, version, body);
    },
    onSuccess: () => afterWrite(),
  });

  const remove = useMutation({
    mutationFn: (serverId: string) => api.deleteVirtualServer(serverId),
    onSuccess: () => invalidate(qk.virtualServers, qk.activity),
  });

  const activate = useMutation({
    mutationFn: (serverId: string) => api.activateVirtualServer(serverId),
    onSuccess: () => afterWrite(),
  });

  const disable = useMutation({
    mutationFn: (serverId: string) => api.disableVirtualServer(serverId),
    onSuccess: () => afterWrite(),
  });

  const validate = useMutation({
    mutationFn: (serverId: string) => api.validateVirtualServer(serverId),
  });

  const addMapping = useMutation({
    mutationFn: (input: import("@/lib/api/types").VirtualMappingInput) => {
      if (!id) return Promise.reject(new Error("virtual server id missing"));
      return api.addVirtualMapping(id, input);
    },
    onSuccess: () => afterWrite(),
  });

  const updateMapping = useMutation({
    mutationFn: (input: {
      mappingId: string;
      patch: import("@/lib/api/types").VirtualMappingUpdate;
    }) => {
      if (!id) return Promise.reject(new Error("virtual server id missing"));
      return api.updateVirtualMapping(id, input.mappingId, input.patch);
    },
    onSuccess: () => afterWrite(),
  });

  const removeMapping = useMutation({
    mutationFn: (mappingId: string) => {
      if (!id) return Promise.reject(new Error("virtual server id missing"));
      return api.removeVirtualMapping(id, mappingId);
    },
    onSuccess: () => afterWrite(),
  });

  const createCredential = useMutation({
    mutationFn: (name: string) => {
      if (!id) return Promise.reject(new Error("virtual server id missing"));
      return api.createVirtualCredential(id, { name });
    },
    onSuccess: () => invalidate(qk.virtualCredentials(id ?? ""), qk.virtualServer(id ?? ""), qk.virtualServers, qk.activity),
  });

  const revokeCredential = useMutation({
    mutationFn: (credentialId: string) => {
      if (!id) return Promise.reject(new Error("virtual server id missing"));
      return api.revokeVirtualCredential(id, credentialId);
    },
    onSuccess: () => invalidate(qk.virtualCredentials(id ?? ""), qk.virtualServer(id ?? ""), qk.virtualServers, qk.activity),
  });

  return {
    create,
    update,
    remove,
    activate,
    disable,
    validate,
    addMapping,
    updateMapping,
    removeMapping,
    createCredential,
    revokeCredential,
  };
}
