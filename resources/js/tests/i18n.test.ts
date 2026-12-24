import { usePage } from '@inertiajs/react';
import { renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vite-plus/test';

import { messages, useTranslation } from '../vendor/monitor/i18n';

// The package writes American English: a British spelling among its texts is a slip.
const BRITISH =
    /\b\w*(recognis|organis|authoris|normalis|colour|behaviour|favour|neighbour|licence|cancell(ed|ing)|centre)\w*/i;

function translationIn(locale: string, translations = {}) {
    vi.mocked(usePage).mockReturnValue({ props: { locale, translations } } as unknown as ReturnType<typeof usePage>);

    return renderHook(() => useTranslation()).result.current;
}

describe('the English texts', () => {
    it('use American spelling', () => {
        const british = Object.entries(messages.en).filter(([, text]) => BRITISH.test(text));

        expect(british).toEqual([]);
    });
});

describe('the translation', () => {
    it('takes the language of a locale written the way of Laravel or of BCP 47', () => {
        expect(translationIn('de_DE').locale).toBe('de');
        expect(translationIn('de-AT').locale).toBe('de');
        expect(translationIn('').locale).toBe('en');
    });

    it('falls back to English for a language that is a name of every object', () => {
        for (const locale of ['constructor', '__proto__', 'toString']) {
            expect(translationIn(locale).t('monitor.overview.late', { count: 3 })).toBe('3 late');
        }
    });

    it("takes the application's wording, shared by whole keys or by groups", () => {
        for (const translations of [{ 'monitor.overview.late': 'Ours' }, { monitor: { overview: { late: 'Ours' } } }]) {
            expect(translationIn('en', translations).t('monitor.overview.late')).toBe('Ours');
        }
    });

    it('replaces each placeholder by its whole name', () => {
        const { t } = translationIn('en', { monitor: { overview: { late: ':count late, :counter so far' } } });

        expect(t('monitor.overview.late', { count: 3, counter: 1 })).toBe('3 late, 1 so far');
        expect(t('monitor.overview.late', { counter: 1 })).toBe(':count late, 1 so far');
    });

    it('replaces only the placeholders it is given', () => {
        const { t } = translationIn('en', { monitor: { overview: { late: ':count late, :constructor' } } });

        expect(t('monitor.overview.late', { count: 3 })).toBe('3 late, :constructor');
    });
});
