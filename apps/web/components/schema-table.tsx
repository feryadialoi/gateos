type Property = { type?: string | string[]; description?: string; enum?: unknown[] };

/** The parameters of a tool, read from its JSON Schema. */
export function SchemaTable({ schema }: { schema?: object }) {
  const { properties = {}, required = [] } = (schema ?? {}) as {
    properties?: Record<string, Property | null>;
    required?: string[];
  };
  const entries = Object.entries(properties);

  if (entries.length === 0) return <p className="text-[13px] text-muted">This tool takes no parameters.</p>;

  return (
    <dl className="grid gap-x-5 gap-y-1 rounded-xl bg-raised px-3.5 py-3 text-[13px] sm:grid-cols-[max-content_minmax(0,1fr)]">
      {entries.map(([name, value]) => {
        const property = value ?? {};
        const type = Array.isArray(property.type) ? property.type.join(" or ") : (property.type ?? "any type");
        return (
          <div key={name} className="contents">
            <dt className="pt-0.5 font-mono text-xs leading-5 [overflow-wrap:anywhere]">{name}</dt>
            <dd className="mb-1.5 text-muted [overflow-wrap:anywhere] sm:mb-0">
              <span className="text-info">{type}</span>, {required.includes(name) ? "required" : "optional"}
              {property.description ? `. ${property.description}` : ""}
            </dd>
          </div>
        );
      })}
    </dl>
  );
}
