import { router } from '@inertiajs/react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import Heartbeats from '../../pages/vendor/monitor/Heartbeats';
import { moment } from '../../vendor/monitor/format';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { type MonitorHeartbeat } from '../../vendor/monitor/types';
import { inLocale, links, Ui } from '../ui';

// The router's method, as setup.ts watches it.
const remove = vi.spyOn(router, 'delete');

const scheduler: MonitorHeartbeat = {
    id: 1,
    kind: 'scheduler',
    name: 'schedule:run',
    expression: null,
    last_seen_at: '2026-12-10T10:00:00Z',
    last_ran_at: null,
    due_at: '2026-12-10T10:06:00Z',
    late_since: null,
    forget: '/admin/monitor/heartbeats/1',
};

const queue: MonitorHeartbeat = {
    ...scheduler,
    id: 2,
    kind: 'queue',
    name: 'default',
    due_at: null,
    forget: '/admin/monitor/heartbeats/2',
};

const task: MonitorHeartbeat = {
    ...scheduler,
    id: 3,
    kind: 'task',
    name: 'reports:send',
    expression: '0 * * * *',
    last_ran_at: '2026-12-10T09:00:00Z',
    due_at: '2026-12-10T10:05:00Z',
    late_since: '2026-12-10T10:05:00Z',
    forget: '/admin/monitor/heartbeats/3',
};

describe.each(['de', 'en'])('Heartbeats (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];

    beforeEach(() => vi.clearAllMocks());

    function show(heartbeats: MonitorHeartbeat[]) {
        inLocale(locale);
        render(
            <Ui>
                <Heartbeats heartbeats={heartbeats} links={links} />
            </Ui>,
        );
    }

    it('lists each sign of life with whether it is on time', () => {
        show([scheduler, queue, task]);

        const table = screen.getByRole('table', { name: t('monitor.tabs.heartbeats') });
        const [, first, second, third] = within(table).getAllByRole('row');
        expect(within(first).getByText('schedule:run')).toBeTruthy();
        expect(within(first).getByText(t('monitor.heartbeats.kinds.scheduler'))).toBeTruthy();
        expect(within(first).getByText(t('monitor.heartbeats.on_time'))).toBeTruthy();
        expect(within(second).getByText(t('monitor.heartbeats.default_queue'))).toBeTruthy();
        expect(within(second).getByText(t('monitor.heartbeats.waiting'))).toBeTruthy();
        expect(within(third).getByText('0 * * * *')).toBeTruthy();
        expect(within(third).getByText(t('monitor.heartbeats.late'))).toBeTruthy();
        expect(
            within(third).getByText(
                t('monitor.heartbeats.late_since').replace(':date', moment(locale, '2026-12-10T10:05:00Z')),
            ),
        ).toBeTruthy();
        expect(screen.getByText(t('monitor.heartbeats.hint'))).toBeTruthy();
    });

    it('stops watching one', async () => {
        show([task]);

        await userEvent.click(
            screen.getByRole('button', {
                name: t('monitor.heartbeats.forget_label').replace(':name', 'reports:send'),
            }),
        );

        expect(remove).toHaveBeenCalledWith('/admin/monitor/heartbeats/3', expect.anything());
    });

    it('says when there are none yet', () => {
        show([]);

        expect(screen.getByText(t('monitor.heartbeats.empty'))).toBeTruthy();
    });
});
