# UI redesign

The GateOS web UI follows the Haulix dashboard
(https://dribbble.com/shots/27229691-UI-UX-Design-for-Logistics-Dashboard-Haulix) and is built
from DesignOS, the shared UI library that AgentOS and MemoryOS can use too. Asked by 兴来大人 on
2026-12-28; the plan was approved the same day.

## Requirements

- R-001: Shared UI comes from the `designos` package, committed as `apps/web/vendor/designos-<version>.tgz`.
  `apps/web/components` keeps only what is specific to GateOS.
  Why: one place to change a component, and builds need no registry for it.
  - AC-001: Given the web image build, when `npm ci` runs, then `designos` installs from `vendor/`.
- R-002: The theme follows the system until the user picks one, and a picked theme wins over the
  system in both directions.
  - AC-002: Given a dark system, when the user picks Light, then every page is light, also after a reload.
- R-003: Text has a contrast of at least 4.5:1 in both themes.
- R-004: On screens up to 720px wide the rail is a bar at the bottom, with a word under each icon,
  and no page scrolls sideways.
  - AC-003: Given a 390px wide window, when each page is opened, then the page is not wider than the window.
- R-005: The Overview shows only values the API returns in full. It does not count one loaded page of
  activity as a total. The activity graph covers the longest of 14 days, 24 hours and one hour that
  the loaded events cover completely, and says which one it is.
  - AC-007: Given more than 100 events in the last 14 days but not in the last 24 hours, when the
    Overview opens, then the graph shows the last 24 hours.
- R-006: A connection test that fails is reported as an error, never as a success.
  - AC-004: Given a server that rejects the test, when Test connection is used in the list or on the
    connection page, then an error message with the reason appears.
- R-007: A failed save in a dialog shows the server's reason in the dialog, whether it was submitted
  with the button or with Enter.
  - AC-005: Given the server refuses a new credential, when Create credential is clicked, then the
    reason appears and the typed name is still there.
- R-008: Search in the top bar (⌘K or Ctrl K) finds connections and tools and opens them.
  - AC-006: Given a tool `notion__search`, when it is chosen in search, then the Explorer opens
    showing that tool.
- R-009: A page that holds a token starts empty when the user comes back to it.
- R-010: When loaded data cannot be refreshed, the page keeps it, and what the user typed, and says so.
  - AC-008: Given a half-filled connection form, when the network returns and the server fails, then the
    form still holds the text and a message says the data is not fresh.
- R-011: Data that cannot be loaded shows an error where it belongs, in plain words, with a way to try again.
  - AC-009: Given a server that fails, when each page is opened, then its title and the error are shown,
    and Try again loads the data once the server works.
- R-012: When the session has ended, the next refresh leads to the sign-in page and back.
- R-013: Search says when connections or tools are still loading or could not be loaded.
