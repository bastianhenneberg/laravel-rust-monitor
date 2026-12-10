import { usePage } from '@inertiajs/react';
import { type ReactNode } from 'react';
import { vi } from 'vite-plus/test';

import { type MonitorTableProps, MonitorUi } from '../vendor/monitor/ui';

// A plain table in place of the application's: the tests check the monitor's pages, not how an application draws
// its lists.
function DataTable<T extends object>({
    label,
    columns,
    rows,
    rowKey,
    empty,
    filters,
    pages,
    query,
}: MonitorTableProps<T>) {
    return (
        <>
            {filters?.map((filter) => (
                <label key={filter.name}>
                    {filter.label}
                    <select name={filter.name}>
                        {filter.options.map((option) => (
                            <option key={option.value} value={option.value}>
                                {option.label}
                            </option>
                        ))}
                    </select>
                </label>
            ))}
            <table aria-label={label} data-query={JSON.stringify(query ?? null)}>
                <thead>
                    <tr>
                        {columns.map((column) => (
                            <th key={column.id} data-show-from={column.showFrom}>
                                {column.header}
                            </th>
                        ))}
                    </tr>
                </thead>
                <tbody>
                    {rows.length === 0 ? (
                        <tr>
                            <td>{empty}</td>
                        </tr>
                    ) : (
                        rows.map((row) => (
                            <tr key={rowKey(row)}>
                                {columns.map((column) => (
                                    <td key={column.id}>{column.cell(row)}</td>
                                ))}
                            </tr>
                        ))
                    )}
                </tbody>
            </table>
            {pages?.next && <a href={pages.next}>next</a>}
        </>
    );
}

export function Ui({ children }: { children: ReactNode }) {
    return <MonitorUi DataTable={DataTable}>{children}</MonitorUi>;
}

/** The page is read in `locale`, without translations of the application's own. */
export function inLocale(locale: string) {
    vi.mocked(usePage).mockReturnValue({ url: '/admin/monitor', props: { locale } } as unknown as ReturnType<
        typeof usePage
    >);
}

export const links = {
    overview: '/admin/monitor',
    issues: '/admin/monitor/issues',
    routes: '/admin/monitor/routes',
    queries: '/admin/monitor/queries',
    jobs: '/admin/monitor/jobs',
    heartbeats: '/admin/monitor/heartbeats',
};

export const timing = {
    name: 'GET /orders/{order}',
    count: 1200,
    failures: 3,
    slow: 4,
    p50_ms: 12.4,
    p95_ms: 180,
    p99_ms: 1450,
    max_ms: 2300,
};

export const issue = {
    id: 7,
    kind: 'request' as const,
    exception_type: 'std::io::Error',
    code_location: 'src/orders.rs:12',
    message: 'order ? not found',
    method: 'GET',
    origin: '/orders/{order}',
    occurrences: 3,
    first_seen_at: '2026-12-01T10:00:00Z',
    last_seen_at: '2026-12-05T08:30:00Z',
    resolved_at: null,
    resolved_by: null,
};

/** Finds a route, job or place in the code that `Path` shows in parts, by its whole text. */
export function path(text: string) {
    return (_: string, element: Element | null) =>
        element?.classList.contains('font-mono') === true && element.textContent === text;
}
