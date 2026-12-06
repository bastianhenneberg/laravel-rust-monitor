import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import { HourChart } from '../../vendor/monitor/components/HourChart';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { inLocale, Ui } from '../ui';

const HOUR = 3_600_000;
const now = Date.UTC(2026, 11, 6, 12, 30);
const hoursAgo = (hours: number) => new Date((Math.floor(now / HOUR) - hours) * HOUR).toISOString();

describe.each(['de', 'en'])('HourChart (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];

    function chart(hours: { hour: string; count: number }[]) {
        inLocale(locale);
        return render(
            <Ui>
                <HourChart hours={hours} now={now} />
            </Ui>,
        ).container;
    }

    it('says so in words when nothing failed in the seven days, instead of an empty chart', () => {
        const container = chart([{ hour: hoursAgo(400), count: 3 }]);

        expect(screen.getByText(t('monitor.issue.history_empty'))).toBeTruthy();
        expect(container.querySelector('svg')).toBeNull();
    });

    it('raises one failure among hundreds to a bar that is seen', () => {
        const container = chart([
            { hour: hoursAgo(0), count: 1 },
            { hour: hoursAgo(1), count: 600 },
        ]);
        const heights = [...container.querySelectorAll('rect')].map((bar) => Number(bar.getAttribute('height')));

        expect(heights).toEqual([48, 8]);
        expect(
            screen.getByRole('img', { name: t('monitor.issue.history_label').replace(':count', '601') }),
        ).toBeTruthy();
    });
});
