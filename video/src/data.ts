// Real output captured with the release build, run from examples/data-analyst
// (`agentcanary check .` with the default rules, then the same inside `fixed/`).
// Headline lines are verbatim; the multi-line detail of each finding is trimmed.
// `time` reported 0.026s total for the first scan and 0.018s total for the second.
export const FINDINGS: string[] = [
  'analyst.py:29:12: AGL204 [high/high, stable] Sensitive data exposed in tool results',
  'analyst.py:32:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval',
  'analyst.py:46:5: AGL301 [high/high, stable] External content promoted to privileged instructions',
  'analyst.py:50:52: AGL501 [medium/high, stable] Agent execution limit explicitly disabled',
];

export const SUMMARY_VULNERABLE = 'scanned 2 files (0 with errors), 4 findings';
export const SUMMARY_FIXED = 'scanned 1 files (0 with errors), 0 findings';
export const SCAN_TIME = '0.03s total';
