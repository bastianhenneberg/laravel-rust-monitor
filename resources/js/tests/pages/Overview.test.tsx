import { cleanup, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import Overview from '../../pages/vendor/monitor/Overview';
import { type MessageKey, messages } from '../../vendor/monitor/i18n';
import { inLocale, links, path, timing, Ui } from '../ui';

describe.each(['de', 'en'])('Overview (%s)', (locale) => {
    const t = (key: MessageKey) => messages[locale][key];

    function show(p95_ms: number | null, requests: number, late_heartbeats = 0) {
        inLocale(locale);
        render(
            <Ui>
                <Overview
                    overview={{
                        period: 'day',
                        open_issues: 4,
                        new_issues: 1,
                        requests,
                        failures: 12,
                        p95_ms,
                        slowest: requests ? [timing] : [],
                        late_heartbeats,
                    }}
                    links={links}
                />
            </Ui>,
        );
    }

    it('shows the figures and the slowest pages', () => {
        show(180, 1200);

        const figure = (key: MessageKey) => screen.getByRole('region', { name: t(key) });
        expect(within(figure('monitor.overview.open_issues')).getByText('4')).toBeTruthy();
        expect(within(figure('monitor.overview.new_issues')).getByText('1')).toBeTruthy();
        expect(
            within(figure('monitor.overview.requests')).getByText(new Intl.NumberFormat(locale).format(1200)),
        ).toBeTruthy();
        const rate = new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 1 }).format(0.01);
        expect(figure('monitor.overview.requests').textContent).toContain(
            t('monitor.overview.failed').replace(':rate', rate),
        );
        expect(within(figure('monitor.overview.p95')).getByText('180 ms')).toBeTruthy();

        const table = screen.getByRole('table', { name: t('monitor.overview.slowest') });
        expect(within(table).getByText(path('GET /orders/{order}'))).toBeTruthy();
        expect(
            within(table).getByText(new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(1.5) + ' s'),
        ).toBeTruthy();
    });

    it('says whether every sign of life is on time', () => {
        show(180, 1200);
        const figure = () => screen.getByRole('region', { name: t('monitor.overview.late_heartbeats') });
        expect(within(figure()).getByText(t('monitor.overview.all_on_time'))).toBeTruthy();
        cleanup();

        show(180, 1200, 2);
        expect(within(figure()).getByText(t('monitor.overview.late').replace(':count', '2'))).toBeTruthy();
    });

    it('says so when there were no requests', () => {
        show(null, 0);

        expect(within(screen.getByRole('region', { name: t('monitor.overview.p95') })).getByText('–')).toBeTruthy();
        expect(screen.getByText(t('monitor.overview.no_requests'))).toBeTruthy();
    });

    it('links the periods and the other parts, marking where it is', () => {
        show(180, 1200);

        const periods = screen.getByRole('group', { name: t('monitor.period.label') });
        expect(
            within(periods)
                .getByRole('link', { name: t('monitor.period.week') })
                .getAttribute('href'),
        ).toBe('/admin/monitor?period=week');
        expect(
            within(periods)
                .getByRole('link', { name: t('monitor.period.day') })
                .getAttribute('aria-current'),
        ).toBe('true');

        const tabs = screen.getByRole('navigation', { name: t('monitor.tabs.label') });
        expect(
            within(tabs)
                .getByRole('link', { name: t('monitor.tabs.overview') })
                .getAttribute('aria-current'),
        ).toBe('page');
        expect(
            within(tabs)
                .getByRole('link', { name: t('monitor.tabs.jobs') })
                .getAttribute('href'),
        ).toBe('/admin/monitor/jobs');
        expect(
            within(tabs)
                .getByRole('link', { name: t('monitor.tabs.heartbeats') })
                .getAttribute('href'),
        ).toBe('/admin/monitor/heartbeats');
    });
});
