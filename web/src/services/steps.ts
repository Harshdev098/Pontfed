import type { Phase, Report } from '../lib/pontmore';

/** How far along the happy path a phase is. The refund path sits between secured and fiat_sent. */
const RANK: Record<Phase, number> = {
    proposed: 0,
    accepted: 1,
    secured: 2,
    refund_authorized: 2.5,
    fiat_sent: 3,
    fiat_confirmed: 4,
    settlement_authorized: 5,
    settled: 6,
    refunded: 6,
    declined: -1,
    cancelled: -1,
    expired: -1,
};

export const rank = (report: Report | null): number => (report ? RANK[report.state.phase] : -1);
export const reached = (report: Report | null, phase: Phase): boolean => rank(report) >= RANK[phase];
export const isDead = (report: Report | null): boolean => !!report && RANK[report.state.phase] < 0;
export const frozen = (report: Report | null): boolean => !!report && (report.state.disputed || report.forked);
