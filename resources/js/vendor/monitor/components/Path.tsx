import { Fragment } from 'react';

/** A route, job or place in the code, which a narrow screen breaks after a `/` or `:` rather than inside a word. */
export function Path({ children, muted = false }: { children: string; muted?: boolean }) {
    return (
        <span className={`font-mono text-xs break-words${muted ? ' text-muted-foreground' : ''}`}>
            {children.split(/(?<=[/:])/).map((part, index) => (
                <Fragment key={index}>
                    {index > 0 && <wbr />}
                    {part}
                </Fragment>
            ))}
        </span>
    );
}
