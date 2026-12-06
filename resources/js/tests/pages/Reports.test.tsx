import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import Jobs from '../../pages/vendor/monitor/Jobs';
import Queries from '../../pages/vendor/monitor/Queries';
import Routes from '../../pages/vendor/monitor/Routes';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { inLocale, issue, links, path, timing, Ui } from '../ui';

const query = { period: 'week', sort: 'p99', direction: 'desc' } as const;

describe.each(['de', 'en'])('Reports (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];

    it('lists the pages with their times, the period keeping the order', () => {
        inLocale(locale);
        render(
            <Ui>
                <Routes routes={[timing]} query={query} links={links} />
            </Ui>,
        );

        const table = screen.getByRole('table', { name: t('monitor.tabs.routes') });
        expect(within(table).getByText(path('GET /orders/{order}'))).toBeTruthy();
        expect(within(table).getByText('12 ms')).toBeTruthy();
        expect(screen.getByRole('link', { name: t('monitor.period.hour') }).getAttribute('href')).toBe(
            '/admin/monitor/routes?period=hour&sort=p99&direction=desc',
        );
        // A period apart from the default narrows the table down, so the table offers to reset it.
        expect(JSON.parse(table.getAttribute('data-query') ?? '')).toEqual({ ...query, period: 'week' });
    });

    it("doesn't count the default period as narrowing the table down", () => {
        inLocale(locale);
        render(
            <Ui>
                <Routes routes={[]} query={{ ...query, period: 'day' }} links={links} />
            </Ui>,
        );

        const table = screen.getByRole('table', { name: t('monitor.tabs.routes') });
        expect(JSON.parse(table.getAttribute('data-query') ?? '')).toEqual({ ...query, period: null });
        expect(screen.getByText(t('monitor.routes.empty'))).toBeTruthy();
    });

    it('lists the slow queries by their shape', () => {
        inLocale(locale);
        render(
            <Ui>
                <Queries
                    queries={[
                        {
                            connection: 'postgres',
                            sql: 'select * from orders where id = ?',
                            code_location: 'src/orders.rs:40',
                            count: 3,
                            total_ms: 900,
                            max_ms: 450,
                        },
                    ]}
                    query={query}
                    links={links}
                />
            </Ui>,
        );

        const table = screen.getByRole('table', { name: t('monitor.tabs.queries') });
        expect(within(table).getByText('select * from orders where id = ?')).toBeTruthy();
        expect(within(table).getByText(path('src/orders.rs:40'))).toBeTruthy();
        expect(within(table).getByText('900 ms')).toBeTruthy();
    });

    it('lists the jobs and the open failures of jobs', () => {
        inLocale(locale);
        render(
            <Ui>
                <Jobs
                    jobs={[]}
                    failing={[{ ...issue, kind: 'job', place: 'SendInvoice', href: '/admin/monitor/issues/9' }]}
                    query={query}
                    links={links}
                />
            </Ui>,
        );

        expect(screen.getByText(t('monitor.jobs.empty'))).toBeTruthy();
        const failing = screen.getByRole('table', { name: t('monitor.jobs.failing') });
        expect(within(failing).getByRole('link', { name: 'std::io::Error' }).getAttribute('href')).toBe(
            '/admin/monitor/issues/9',
        );
    });
});
