import { render } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import { Path } from '../../vendor/monitor/components/Path';

/** The pieces a narrow screen may put on lines of their own: the text between the `<wbr>`s. */
function lines(container: HTMLElement): string[] {
    const pieces = [''];
    container.firstElementChild?.childNodes.forEach((node) => {
        if (node.nodeName === 'WBR') {
            pieces.push('');
        } else {
            pieces[pieces.length - 1] += node.textContent ?? '';
        }
    });
    return pieces;
}

describe('Path', () => {
    it('breaks before a slash or after a colon, not inside a word', () => {
        const { container } = render(<Path>{'GET /orders/{order}/items'}</Path>);
        const code = render(<Path muted>{'src/http/orders.rs:41'}</Path>).container;

        expect(container.textContent).toBe('GET /orders/{order}/items');
        expect(lines(container)).toEqual(['GET /orders', '/{order}', '/items']);
        expect(code.textContent).toBe('src/http/orders.rs:41');
        expect(lines(code)).toEqual(['src', '/http', '/orders.rs:', '41']);
        expect(code.firstElementChild?.className).toContain('text-muted-foreground');
        // A part wider than the line breaks anywhere, so a long name doesn't widen the page on a phone.
        expect(code.firstElementChild?.className).toContain('wrap-anywhere');
    });

    it('keeps each part whole where it fits, also at a hyphen', () => {
        const { container } = render(<Path>{'/service-accounts/{service_account}'}</Path>);
        const parts = [...container.querySelectorAll('span > span')];

        expect(parts.map((part) => part.textContent)).toEqual(['/service-accounts', '/{service_account}']);
        parts.forEach((part) => expect(part.className).toContain('inline-block'));
    });

    it('puts the method apart, so a route that fits keeps its hyphen', () => {
        const { container } = render(<Path>{'GET /forgot-password'}</Path>);
        const parts = [...container.querySelectorAll('span > span')];

        expect(container.textContent).toBe('GET /forgot-password');
        expect(parts.map((part) => part.textContent)).toEqual(['GET', '/forgot-password']);
        expect(container.querySelectorAll('wbr')).toHaveLength(0);
    });

    it('keeps the slash that starts a path with its first part', () => {
        const { container } = render(<Path>{'/orders/{order}'}</Path>);

        expect(lines(container)).toEqual(['/orders', '/{order}']);
    });
});
