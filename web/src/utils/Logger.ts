/** Tiny logger so debug output can be switched off in one place. */
let enabled = typeof localStorage !== 'undefined' && localStorage.getItem('pontfedDebug') === 'true';

const logger = {
    log: (...args: unknown[]) => {
        if (enabled) console.log('[pontfed]', ...args);
    },
    error: (...args: unknown[]) => console.error('[pontfed]', ...args),
    setDebug: (on: boolean) => {
        enabled = on;
        localStorage.setItem('pontfedDebug', String(on));
    },
};

export default logger;
