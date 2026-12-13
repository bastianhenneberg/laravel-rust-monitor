import { router } from '@inertiajs/react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import { type MonitorIssue } from '@/wayfinder/pages';

import Issue from '../../pages/vendor/monitor/Issue';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { inLocale, issue, tabs, path, Ui } from '../ui';

// The router's methods, as setup.ts watches them.
const post = vi.spyOn(router, 'post');
const remove = vi.spyOn(router, 'delete');

describe.each(['de', 'en'])('Issue (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];
    const hour = (hoursAgo: number) =>
        new Date(Math.floor(Date.now() / 3_600_000 - hoursAgo) * 3_600_000).toISOString();

    beforeEach(() => vi.clearAllMocks());

    function show(
        state: { status: 'open' } | { status: 'resolved'; at: string; by: number | null },
        shown: MonitorIssue = issue,
    ) {
        inLocale(locale);
        render(
            <Ui>
                <Issue
                    issue={shown}
                    place="GET /orders/{order}"
                    state={state}
                    hours={[
                        { hour: hour(0), count: 2 },
                        { hour: hour(30), count: 5 },
                        { hour: hour(400), count: 9 },
                    ]}
                    resolution="/admin/monitor/issues/7/resolution"
                    tabs={tabs}
                />
            </Ui>,
        );
    }

    it('shows the group with its message and its last seven days', () => {
        show({ status: 'open' });

        const heading = screen.getByRole('heading', { level: 1, name: 'std::io::Error' });
        // A long type name breaks anywhere rather than widening the page on a phone.
        expect(heading.className).toContain('wrap-anywhere');
        expect(heading.parentElement?.className).toContain('min-w-0');
        expect(within(screen.getByRole('banner')).getByText(path('GET /orders/{order}'))).toBeTruthy();
        expect(screen.getByText('order ? not found')).toBeTruthy();
        expect(screen.getByText(t('monitor.issue.message_hint'))).toBeTruthy();
        expect(screen.getByText(t('monitor.statuses.open'))).toBeTruthy();
        // The hour from 400 hours ago lies before the seven days.
        expect(screen.getByRole('img', { name: t('monitor.issue.history_label').replace(':count', '7') })).toBeTruthy();
        expect(screen.getByText(t('monitor.issue.now'))).toBeTruthy();
    });

    it('says that only the type and place are kept when the message is not', () => {
        show({ status: 'open' }, { ...issue, message: '' });

        expect(screen.getByText(t('monitor.issue.message_not_kept'))).toBeTruthy();
        expect(screen.queryByText(t('monitor.issue.message_hint'))).toBeNull();
    });

    it('names a sign of life that did not come by what is late', () => {
        show(
            { status: 'open' },
            {
                ...issue,
                kind: 'task',
                exception_type: 'monitor::TaskMissed',
                code_location: null,
                message: '0 * * * *',
            },
        );

        expect(screen.getByRole('heading', { level: 1, name: t('monitor.lapses.task_missed') })).toBeTruthy();
        expect(screen.getByText(t('monitor.lapses.hint'))).toBeTruthy();
        expect(screen.getByText('0 * * * *')).toBeTruthy();
    });

    it('resolves an open group', async () => {
        show({ status: 'open' });

        await userEvent.click(screen.getByRole('button', { name: t('monitor.issue.resolve') }));

        expect(post).toHaveBeenCalledWith('/admin/monitor/issues/7/resolution', {}, expect.anything());
    });

    it('opens a resolved group again and says when it was resolved', async () => {
        show({ status: 'resolved', at: '2026-12-05T09:00:00Z', by: 1 });

        expect(screen.getByText(t('monitor.statuses.resolved'))).toBeTruthy();
        expect(screen.getByText(new RegExp(t('monitor.issue.resolved_at').split(':date')[0]))).toBeTruthy();

        await userEvent.click(screen.getByRole('button', { name: t('monitor.issue.reopen') }));

        expect(remove).toHaveBeenCalledWith('/admin/monitor/issues/7/resolution', expect.anything());
    });
});
