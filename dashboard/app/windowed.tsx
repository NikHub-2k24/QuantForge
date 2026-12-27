import { useState, type ReactNode } from "react";
// Fixed-height rows with four extra rows on either side of the viewport.
export function Windowed<T>({
  headers,
  rows,
  render,
}: {
  headers: string[];
  rows: T[];
  render: (item: T) => ReactNode;
}) {
  const [offset, set] = useState(0);
  const first = Math.min(
    Math.max(0, rows.length - 16),
    Math.max(0, offset - 4),
  );
  const end = Math.min(rows.length, first + 16);
  const space = (n: number) =>
    n > 0 ? (
      <tr aria-hidden>
        <td
          colSpan={headers.length}
          style={{ height: n * 42, padding: 0, border: 0 }}
        />
      </tr>
    ) : null;
  return (
    <div
      className="scroll"
      tabIndex={0}
      onScroll={(e) => set(Math.floor(e.currentTarget.scrollTop / 42))}
    >
      <table className="windowed" aria-rowcount={rows.length + 1}>
        <thead>
          <tr>
            {headers.map((h) => (
              <th key={h}>{h}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {space(first)}
          {rows.slice(first, end).map(render)}
          {space(rows.length - end)}
        </tbody>
      </table>
    </div>
  );
}
