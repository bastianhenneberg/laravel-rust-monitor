import { router } from '@inertiajs/react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import { type MonitorListedHeartbeat } from '@/wayfinder/pages';

import Heartbeats from '../../pages/vendor/monitor/Heartbeats';
import { moment } from '../../vendor/monitor/format';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { inLocale, tabs, Ui } from '../ui';

// The router's method, as setup.ts watches it.
const remove = vi.spyOn(router, 'delete');

const scheduler: MonitorListedHeartbeat = {
    id: 1,
    kind: 'scheduler',
    name: 'schedule:run',
    expression: null,
    last_seen_at: '2026-12-10T10:00:00Z',
    last_ran_at: null,
    due_at: '2026-12-10T10:06:00Z',
    late_since: null,
    mails_paused_until: null,
    shares_name: false,
    forgettable: false,
    forget: null,
};

const queue: MonitorListedHeartbeat = {
    ...scheduler,
    id: 2,
    kind: 'queue',
    name: 'default',
    due_at: null,
};

const task: MonitorListedHeartbeat = {
    ...scheduler,
    id: 3,
    kind: 'task',
    name: 'reports:send',
    expression: '0 * * * *',
    last_ran_at: '2026-12-10T09:00:00Z',
    due_at: '2026-12-10T10:05:00Z',
    late_since: '2026-12-10T10:05:00Z',
    forgettable: true,
    forget: '/admin/monitor/heartbeats/3',
};

describe.each(['de', 'en'])('Heartbeats (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];

    beforeEach(() => vi.clearAllMocks());

    function show(heartbeats: MonitorListedHeartbeat[]) {
        inLocale(locale);
        render(
            <Ui>
                <Heartbeats heartbeats={heartbeats} tabs={tabs} />
            </Ui>,
        );
    }

    // A name that doesn't break pushed the column with the state past the edge of a phone.
    it('breaks a long name rather than widen the table, and keeps a width for ordinary ones', () => {
        show([task]);

        const name = screen.getByText('reports:send');
        expect(name.parentElement?.className).toContain('wrap-anywhere');
        expect(name.parentElement?.className).toContain('min-w-36');
    });

    it('lists each sign of life with whether it is on time', () => {
        show([scheduler, queue, task]);

        const table = screen.getByRole('table', { name: t('monitor.tabs.heartbeats') });
        const [, first, second, third] = within(table).getAllByRole('row');
        expect(within(first).getByText('schedule:run')).toBeTruthy();
        expect(within(first).getByText(t('monitor.heartbeats.kinds.scheduler'))).toBeTruthy();
        expect(within(first).getByText(t('monitor.heartbeats.on_time'))).toBeTruthy();
        expect(within(second).getByText(t('monitor.heartbeats.default_queue'))).toBeTruthy();
        expect(within(second).getByText(t('monitor.heartbeats.answered'))).toBeTruthy();
        expect(within(third).getByText('0 * * * *')).toBeTruthy();
        expect(within(third).getByText(t('monitor.heartbeats.late'))).toBeTruthy();
        expect(
            within(third).getByText(
                t('monitor.heartbeats.late_since').replace(':date', moment(locale, '2026-12-10T10:05:00Z')),
            ),
        ).toBeTruthy();
        expect(screen.getByText(t('monitor.heartbeats.hint'))).toBeTruthy();
    });

    it('says when a sign of life flaps, and when two tasks seem to share a name', () => {
        show([
            { ...scheduler, mails_paused_until: '2026-12-10T11:07:00Z' },
            { ...task, late_since: null, shares_name: true },
        ]);

        const [, flapping, shared] = within(screen.getByRole('table')).getAllByRole('row');
        expect(
            within(flapping).getByText(
                t('monitor.heartbeats.mails_paused').replace(':date', moment(locale, '2026-12-10T11:07:00Z')),
            ),
        ).toBeTruthy();
        expect(
            within(shared).getByText(t('monitor.heartbeats.shares_name').replace(':name', 'reports:send')),
        ).toBeTruthy();
    });

    it('says nothing of either while it is not so', () => {
        show([scheduler, task]);

        expect(screen.queryByText(t('monitor.heartbeats.shares_name').replace(':name', 'reports:send'))).toBeNull();
        expect(screen.queryByText(t('monitor.heartbeats.mails_paused').split(':date')[0], { exact: false })).toBeNull();
    });

    it('offers to stop watching only what would stay away', () => {
        show([scheduler, queue, task]);

        const [, first, second, third] = within(screen.getByRole('table')).getAllByRole('row');
        expect(within(first).queryByRole('button')).toBeNull();
        expect(within(second).queryByRole('button')).toBeNull();
        expect(within(third).getAllByRole('button', { name: /reports:send/ })).toHaveLength(2);
    });

    it('puts the button under the name on a phone, and in its own column from sm on', () => {
        show([task]);

        const [, row] = within(screen.getByRole('table')).getAllByRole('row');
        const [nameCell] = within(row).getAllByRole('cell');
        expect(within(nameCell).getByRole('button').className).toContain('sm:hidden');
        const forgetColumn = screen.getByRole('columnheader', { name: t('monitor.heartbeats.forget') });
        expect(forgetColumn.dataset.showFrom).toBe('sm');
    });

    it('stops watching one', async () => {
        show([task]);

        const [phone, wide] = screen.getAllByRole('button', {
            name: t('monitor.heartbeats.forget_label').replace(':name', 'reports:send'),
        });
        await userEvent.click(phone);
        await userEvent.click(wide);

        expect(remove).toHaveBeenNthCalledWith(1, '/admin/monitor/heartbeats/3', expect.anything());
        expect(remove).toHaveBeenNthCalledWith(2, '/admin/monitor/heartbeats/3', expect.anything());
    });

    it('says when there are none yet', () => {
        show([]);

        expect(screen.getByText(t('monitor.heartbeats.empty'))).toBeTruthy();
    });
});
