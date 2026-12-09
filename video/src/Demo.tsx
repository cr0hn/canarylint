import React from 'react';
import {AbsoluteFill, useCurrentFrame} from 'remotion';
import {FINDINGS, SCAN_TIME, SUMMARY_FIXED, SUMMARY_VULNERABLE} from './data';

const C = {
  bg: '#faf8f3',
  bar: '#ece8dd',
  text: '#26231f',
  muted: '#8a8478',
  rule: '#1d4f9c',
  high: '#b3261e',
  medium: '#9a5b00',
  ok: '#2f7d32',
};
const FONT = 'Menlo, "SF Mono", Monaco, "Courier New", monospace';
const SIZE = 29;

const CMD1 = 'agentcanary check .';
const CMD2 = 'cd fixed && agentcanary check .';
const T_CLEAR = 390;

const typed = (s: string, frame: number, start: number) =>
  s.slice(0, Math.max(0, Math.min(s.length, Math.floor((frame - start) / 2))));

const Prompt: React.FC<{text: string; cursor: boolean}> = ({text, cursor}) => (
  <div style={{whiteSpace: 'pre'}}>
    <span style={{color: C.ok}}>$ </span>
    {text}
    {cursor ? <span style={{background: C.text, color: C.bg}}> </span> : null}
  </div>
);

// Splits "path:l:c: RULE [sev/conf, stable] message" into coloured parts, message on its own line.
const Finding: React.FC<{line: string}> = ({line}) => {
  const m = line.match(/^(\S+): (AGL\d+) \[(\w+)\/(\w+), (\w+)\] (.*)$/);
  if (!m) return <div>{line}</div>;
  const [, loc, id, sev, conf, stab, msg] = m;
  const sevColor = sev === 'medium' ? C.medium : C.high;
  return (
    <div style={{marginBottom: 14, whiteSpace: 'pre'}}>
      <div>
        <span style={{color: C.muted}}>{loc}: </span>
        <span style={{color: C.rule, fontWeight: 700}}>{id}</span>
        <span style={{color: C.muted}}> [</span>
        <span style={{color: sevColor, fontWeight: 700}}>{sev}</span>
        <span style={{color: C.muted}}>/{conf}, {stab}]</span>
      </div>
      <div>{'  ' + msg}</div>
    </div>
  );
};

export const Demo: React.FC = () => {
  const frame = useCurrentFrame();
  const blink = Math.floor(frame / 15) % 2 === 0;
  const second = frame >= T_CLEAR;

  return (
    <AbsoluteFill style={{background: C.bg, fontFamily: FONT, fontSize: SIZE, color: C.text}}>
      <div style={{height: 56, background: C.bar, display: 'flex', alignItems: 'center', padding: '0 24px', gap: 10}}>
        {['#e0a39e', '#e6cf93', '#a9cfa3'].map((c) => (
          <div key={c} style={{width: 16, height: 16, borderRadius: 8, background: c}} />
        ))}
        <span style={{marginLeft: 16, fontSize: 22, color: C.muted}}>agentcanary</span>
      </div>
      <div style={{padding: '36px 56px', lineHeight: 1.4}}>
        {!second ? (
          <>
            <Prompt text={typed(CMD1, frame, 15)} cursor={frame < 90 || blink} />
            <div style={{height: 20}} />
            {FINDINGS.map((f, i) =>
              frame >= 90 + i * 35 ? <Finding key={f} line={f} /> : null,
            )}
            {frame >= 200 ? (
              <div style={{color: C.high, fontWeight: 700, marginTop: 8}}>{SUMMARY_VULNERABLE}</div>
            ) : null}
            {frame >= 220 ? <div style={{color: C.muted}}>time: {SCAN_TIME}</div> : null}
          </>
        ) : (
          <>
            <Prompt text={typed(CMD2, frame, T_CLEAR + 15)} cursor={frame < T_CLEAR + 90 || blink} />
            <div style={{height: 20}} />
            {frame >= T_CLEAR + 110 ? (
              <div style={{color: C.ok, fontWeight: 700}}>{SUMMARY_FIXED}</div>
            ) : null}
            {frame >= T_CLEAR + 140 ? <div style={{color: C.muted}}>time: {SCAN_TIME}</div> : null}
          </>
        )}
      </div>
    </AbsoluteFill>
  );
};
