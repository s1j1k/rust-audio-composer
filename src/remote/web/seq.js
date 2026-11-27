// Drum step sequencer on the phone / iPad: shown automatically when the desktop's
// selected track is a drum track. Mirrors the desktop sequencer's pattern for the
// current bar; tapping a step toggles it there.
'use strict';

let seqState = null;
let seqKeys = false; // the user chose the keyboard while on a drum track

function seqCell(row, step) {
  return document.querySelector(`#seq-grid .cell[data-r="${row}"][data-s="${step}"]`);
}

function buildSeqGrid(m) {
  const grid = $('seq-grid');
  grid.innerHTML = '';
  grid.style.gridTemplateColumns = `minmax(64px, 96px) repeat(${m.steps}, 1fr)`;
  m.rows.forEach((name, r) => {
    const label = document.createElement('div');
    label.className = 'row-label';
    label.textContent = name;
    grid.appendChild(label);
    for (let s = 0; s < m.steps; s++) {
      const c = document.createElement('div');
      c.className = 'cell' + (Math.floor(s / 4) % 2 ? ' alt' : '');
      c.dataset.r = r;
      c.dataset.s = s;
      grid.appendChild(c);
    }
  });
  grid.dataset.shape = `${m.rows.length}x${m.steps}`;
}

function paintSeq(m) {
  for (let r = 0; r < m.rows.length; r++) {
    for (let s = 0; s < m.steps; s++) {
      const el = seqCell(r, s);
      if (!el) continue;
      const v = m.cells[r * m.steps + s] || 0;
      el.classList.toggle('on', v > 0);
      el.style.setProperty('--v', (v / 100).toFixed(2));
      el.classList.toggle('now', s === m.step);
    }
  }
}

function applySeq(m) {
  const wasOn = seqState && seqState.on;
  seqState = m;
  $('seq-btn').classList.toggle('hidden', !m.on);
  if (!m.on) {
    document.body.classList.remove('seq-mode');
    return;
  }
  if (!wasOn) seqKeys = false; // just switched to a drum track: show the steps
  document.body.classList.toggle('seq-mode', !seqKeys);
  $('seq-btn').textContent = seqKeys ? 'STEPS' : 'KEYS';
  $('seq-track').textContent = m.track;
  $('seq-run').textContent = m.running ? 'PAUSE' : 'RUN';
  $('seq-run').classList.toggle('on', m.running);
  $('seq-hint').textContent = m.recording
    ? 'Recording: steps go onto the timeline'
    : 'Preview: press REC to write steps to the timeline';
  const grid = $('seq-grid');
  if (grid.dataset.shape !== `${m.rows.length}x${m.steps}`) buildSeqGrid(m);
  paintSeq(m);
}

$('seq-grid').addEventListener('pointerdown', (e) => {
  const c = e.target.closest('.cell');
  if (!c || !seqState) return;
  e.preventDefault();
  const row = +c.dataset.r;
  const step = +c.dataset.s;
  // Show it straight away; the desktop's reply confirms it.
  const i = row * seqState.steps + step;
  seqState.cells[i] = seqState.cells[i] ? 0 : 72;
  paintSeq(seqState);
  send({ t: 'seq_tog', row, step });
});

$('seq-run').addEventListener('click', () => {
  send({ t: 'seq_run', on: !(seqState && seqState.running) });
});

$('seq-btn').addEventListener('click', () => {
  seqKeys = !seqKeys;
  if (seqState) applySeq(seqState);
  if (seqKeys) buildKeys(); // the keyboard may have been laid out while hidden
});
