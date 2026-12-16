/** @type {import('tailwindcss').Config} */
export default {
    content: ['./index.html', './src/**/*.{ts,tsx}'],
    theme: {
        extend: {
            fontFamily: {
                sans: ['Inter', 'ui-sans-serif', 'system-ui', 'sans-serif'],
                mono: ['JetBrains Mono', 'ui-monospace', 'SFMono-Regular', 'monospace'],
            },
            keyframes: {
                'fade-in': { from: { opacity: '0', transform: 'translateY(4px)' }, to: { opacity: '1', transform: 'none' } },
                'pulse-ring': { '0%': { boxShadow: '0 0 0 0 rgba(99,102,241,.55)' }, '100%': { boxShadow: '0 0 0 10px rgba(99,102,241,0)' } },
            },
            animation: { 'fade-in': 'fade-in .25s ease-out', 'pulse-ring': 'pulse-ring 1.6s ease-out infinite' },
        },
    },
    plugins: [],
};
