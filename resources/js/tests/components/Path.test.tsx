import { render } from '@testing-library/react';
import { describe, expect, it } from 'vite-plus/test';

import { Path } from '../../vendor/monitor/components/Path';

describe('Path', () => {
    it('breaks after a slash or a colon, not inside a word', () => {
        const { container } = render(<Path>{'GET /orders/{order}'}</Path>);
        const code = render(<Path muted>{'src/http/orders.rs:41'}</Path>).container;

        expect(container.textContent).toBe('GET /orders/{order}');
        expect(container.querySelectorAll('wbr')).toHaveLength(2);
        expect(code.textContent).toBe('src/http/orders.rs:41');
        expect(code.querySelectorAll('wbr')).toHaveLength(3);
        expect(code.firstElementChild?.className).toContain('text-muted-foreground');
    });
});
