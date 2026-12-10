import { router, setLayoutProps, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';

import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';

import { moment } from '../../../vendor/monitor/format';
import { MonitorTabs, PageHeader } from '../../../vendor/monitor/frame';
import { useTranslation } from '../../../vendor/monitor/i18n';
import { type MonitorHeartbeat, type MonitorLinks } from '../../../vendor/monitor/types';
import { useDataTable } from '../../../vendor/monitor/ui';

interface HeartbeatsProps {
    heartbeats: MonitorHeartbeat[];
    links: MonitorLinks;
}

export default function Heartbeats({ heartbeats, links }: HeartbeatsProps) {
    const { t, locale } = useTranslation();
    const { url } = usePage();
    const DataTable = useDataTable();
    const [forgetting, setForgetting] = useState<number | null>(null);
    const title = t('monitor.tabs.heartbeats');

    useEffect(() => {
        setLayoutProps({
            breadcrumbs: [
                { title: t('monitor.title'), href: links.overview },
                { title, href: url },
            ],
        });
    }, [t, title, url, links.overview]);

    const when = (at: string | null) => (at ? moment(locale, at) : t('monitor.heartbeats.never'));
    const isDefaultQueue = (heartbeat: MonitorHeartbeat) => heartbeat.kind === 'queue' && heartbeat.name === 'default';
    const name = (heartbeat: MonitorHeartbeat) =>
        isDefaultQueue(heartbeat) ? t('monitor.heartbeats.default_queue') : heartbeat.name;
    const forget = (heartbeat: MonitorHeartbeat) =>
        router.delete(heartbeat.forget, {
            preserveScroll: true,
            onStart: () => setForgetting(heartbeat.id),
            onFinish: () => setForgetting(null),
        });

    return (
        <div className="grid grid-cols-1 gap-6">
            <PageHeader title={title} description={t('monitor.heartbeats.hint')} />
            <MonitorTabs links={links} current="heartbeats" />
            <DataTable
                id="monitor-heartbeats"
                label={title}
                rows={heartbeats}
                rowKey={(heartbeat) => heartbeat.id}
                empty={t('monitor.heartbeats.empty')}
                columns={[
                    {
                        id: 'name',
                        header: t('monitor.heartbeats.name'),
                        cell: (heartbeat) => (
                            <div className="grid min-w-0 gap-1">
                                <span
                                    className={
                                        isDefaultQueue(heartbeat) ? 'font-medium' : 'font-mono text-sm break-words'
                                    }
                                >
                                    {name(heartbeat)}
                                </span>
                                <span className="text-xs text-muted-foreground">
                                    {t(`monitor.heartbeats.kinds.${heartbeat.kind}`)}
                                </span>
                            </div>
                        ),
                    },
                    {
                        id: 'status',
                        header: t('monitor.heartbeats.status'),
                        cell: (heartbeat) =>
                            heartbeat.late_since ? (
                                <div className="grid justify-items-start gap-1">
                                    <Badge variant="destructive">{t('monitor.heartbeats.late')}</Badge>
                                    <span className="text-xs text-muted-foreground">
                                        {t('monitor.heartbeats.late_since', {
                                            date: moment(locale, heartbeat.late_since),
                                        })}
                                    </span>
                                </div>
                            ) : (
                                <Badge variant={heartbeat.due_at ? 'secondary' : 'outline'}>
                                    {t(heartbeat.due_at ? 'monitor.heartbeats.on_time' : 'monitor.heartbeats.waiting')}
                                </Badge>
                            ),
                    },
                    {
                        id: 'expression',
                        header: t('monitor.heartbeats.expression'),
                        cell: (heartbeat) =>
                            heartbeat.expression && (
                                <code className="font-mono text-xs whitespace-nowrap">{heartbeat.expression}</code>
                            ),
                        showFrom: 'lg',
                    },
                    {
                        id: 'last_seen',
                        header: t('monitor.heartbeats.last_seen'),
                        cell: (heartbeat) => when(heartbeat.last_seen_at),
                        showFrom: 'sm',
                        className: 'whitespace-nowrap',
                    },
                    {
                        id: 'last_ran',
                        header: t('monitor.heartbeats.last_ran'),
                        cell: (heartbeat) => heartbeat.kind === 'task' && when(heartbeat.last_ran_at),
                        showFrom: 'md',
                        className: 'whitespace-nowrap',
                    },
                    {
                        id: 'due',
                        header: t('monitor.heartbeats.due'),
                        cell: (heartbeat) => heartbeat.due_at && moment(locale, heartbeat.due_at),
                        showFrom: 'md',
                        className: 'whitespace-nowrap',
                    },
                    {
                        id: 'forget',
                        header: t('monitor.heartbeats.forget'),
                        cell: (heartbeat) => (
                            <Button
                                variant="ghost"
                                size="sm"
                                disabled={forgetting === heartbeat.id}
                                aria-label={t('monitor.heartbeats.forget_label', { name: name(heartbeat) })}
                                onClick={() => forget(heartbeat)}
                            >
                                {t('monitor.heartbeats.forget')}
                            </Button>
                        ),
                        className: 'text-right',
                    },
                ]}
            />
        </div>
    );
}
