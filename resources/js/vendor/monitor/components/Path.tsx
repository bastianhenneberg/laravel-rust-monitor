import { Fragment } from 'react';

/**
 * A route, job or place in the code, which a narrow screen breaks before a `/` or after a `:` rather than inside a
 * word. A `/` that starts a path stays with its first part, so no line ends in a lone slash.
 */
export function Path({ children, muted = false }: { children: string; muted?: boolean }) {
    return (
        <span className={`font-mono text-xs break-words${muted ? ' text-muted-foreground' : ''}`}>
            {children.split(/(?<=\S)(?=\/)|(?<=:)/).map((part, index) => (
                <Fragment key={index}>
                    {index > 0 && <wbr />}
                    {part}
                </Fragment>
            ))}
        </span>
    );
}
