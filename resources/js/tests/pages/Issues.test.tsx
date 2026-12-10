import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import Issues from '../../pages/vendor/monitor/Issues';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { inLocale, issue, links, path, Ui } from '../ui';

describe.each(['de', 'en'])('Issues (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];

    function show(rows: number) {
        inLocale(locale);
        render(
            <Ui>
                <Issues
                    issues={
                        rows
                            ? [
                                  { ...issue, place: 'GET /orders/{order}', href: '/admin/monitor/issues/7' },
                                  {
                                      ...issue,
                                      id: 8,
                                      kind: 'job',
                                      exception_type: 'monitor::QueueStalled',
                                      code_location: null,
                                      message: '',
                                      place: 'default',
                                      href: '/admin/monitor/issues/8',
                                  },
                              ]
                            : []
                    }
                    pages={{ current: 1, last: 2, total: 26, previous: null, next: '/admin/monitor/issues?page=2' }}
                    query={{ status: 'open', kind: 'job' }}
                    statuses={['open', 'resolved', 'all']}
                    kinds={['request', 'job', 'task']}
                    links={links}
                />
            </Ui>,
        );
    }

    it('lists the groups, each linking to its page', () => {
        show(1);

        const table = screen.getByRole('table', { name: t('monitor.tabs.issues') });
        expect(within(table).getByRole('link', { name: 'std::io::Error' }).getAttribute('href')).toBe(
            '/admin/monitor/issues/7',
        );
        expect(within(table).getByText('order ? not found')).toBeTruthy();
        expect(
            within(table)
                .getByRole('link', { name: t('monitor.lapses.queue_stalled') })
                .getAttribute('href'),
        ).toBe('/admin/monitor/issues/8');
        expect(within(table).getByText(path('GET /orders/{order}'))).toBeTruthy();
        expect(within(table).getByText(t('monitor.kinds.request'))).toBeTruthy();
        expect(screen.getByRole('link', { name: 'next' }).getAttribute('href')).toBe('/admin/monitor/issues?page=2');
        // Open ones are the default, so only the kind narrows the table down.
        expect(JSON.parse(table.getAttribute('data-query') ?? '')).toEqual({ status: null, kind: 'job' });
    });

    it('chooses the status by link, keeping the kind, and filters by kind', () => {
        show(0);

        const statuses = screen.getByRole('group', { name: t('monitor.statuses.label') });
        expect(
            within(statuses)
                .getByRole('link', { name: t('monitor.statuses.resolved') })
                .getAttribute('href'),
        ).toBe('/admin/monitor/issues?status=resolved&kind=job');
        expect(
            within(statuses)
                .getByRole('link', { name: t('monitor.statuses.open') })
                .getAttribute('aria-current'),
        ).toBe('true');
        expect(screen.getByRole('option', { name: t('monitor.kinds.task') })).toBeTruthy();
        expect(screen.getByText(t('monitor.issues.empty'))).toBeTruthy();
    });
});
