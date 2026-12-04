const desktop = document.querySelector('.desktop');
const toolbar = document.querySelector('.demo-toolbar');
const tabs = Array.from(document.querySelectorAll('[data-scene-button]'));
const scenes = Array.from(document.querySelectorAll('.demo-scene'));
const playButton = document.querySelector('.play-toggle');
const status = document.getElementById('demo-status');
const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
const tabList = document.querySelector('.scene-tabs');
const indicator = document.querySelector('.scene-indicator');
const transitions = new Map();
const primaryContent = new Map(scenes.map((scene) => [scene, scene.querySelector('.demo-primary').innerHTML]));
const messages = {
  agent: ['已允许，继续工作吧。', '不用切回终端，也能处理这次请求。', '授权结果 · 交互演示'],
  phone: ['顺手复制，接着登录。', '重要的信息，不必藏在另一个屏幕里。', '复制完成 · 交互演示'],
  rest: ['好，忙完这一点再休息。', '可以推迟，也可以跳过。节奏由你决定。', '5 分钟后提醒 · 交互演示'],
};
const sequence = Object.keys(messages).flatMap((scene) => [
  { scene, resolved: false, hold: 3400 },
  { scene, resolved: true, hold: 2000 },
]);

let frame = 0;
let timer = null;
let remaining = sequence[0].hold;
let deadline = 0;
let inView = false;
let requested = !motion.matches;

function durationFor(kind) {
  if (motion.matches || desktop.dataset.instant === 'true') return 150;
  return parseFloat(getComputedStyle(document.documentElement).getPropertyValue(`--${kind}-duration`));
}

function visualState(element) {
  const style = getComputedStyle(element);
  return { opacity: style.opacity, transform: style.transform };
}

function cancelTransition(element) {
  transitions.get(element)?.cancel();
  transitions.delete(element);
  if (element.classList.contains('demo-primary')) {
    delete element.dataset.moving;
    element.closest('.demo-scene').querySelector('.action-origin')?.remove();
  }
}

function animateElement(element, keyframes, duration, curve = '--ease-out') {
  cancelTransition(element);
  if (!element.animate) return;
  const easing = getComputedStyle(document.documentElement).getPropertyValue(curve).trim();
  const animation = element.animate(keyframes, { duration, easing });
  transitions.set(element, animation);
  if (element.classList.contains('demo-primary')) element.dataset.moving = 'true';
  animation.onfinish = () => {
    if (transitions.get(element) === animation) {
      transitions.delete(element);
      if (element.classList.contains('demo-primary')) {
        delete element.dataset.moving;
        element.closest('.demo-scene').querySelector('.action-origin')?.remove();
      }
    }
  };
  return animation;
}

function positionIndicator(animate = true) {
  if (toolbar.hidden) return;
  const tab = tabs.find((item) => item.getAttribute('aria-selected') === 'true');
  const previous = indicator.hidden ? null : indicator.getBoundingClientRect();
  const target = tab.getBoundingClientRect();
  const origin = tabList.getBoundingClientRect();
  const targetX = target.left - origin.left - tabList.clientLeft;
  const targetY = target.top - origin.top - tabList.clientTop;
  cancelTransition(indicator);
  indicator.style.width = `${target.width / 16}rem`;
  indicator.style.height = `${target.height / 16}rem`;
  indicator.style.transform = `translate(${targetX}px, ${targetY}px)`;
  indicator.hidden = false;
  tabList.dataset.indicator = 'true';
  if (!animate || !previous || motion.matches || desktop.dataset.instant === 'true') return;
  const transformFor = (rect) => `translate(${rect.left - origin.left - tabList.clientLeft}px, ${rect.top - origin.top - tabList.clientTop}px) scale(${rect.width / target.width}, ${rect.height / target.height})`;
  const left = Math.min(previous.left, target.left);
  const right = Math.max(previous.right, target.right);
  animateElement(indicator, [
    { transform: transformFor(previous) },
    { transform: transformFor({ left, top: target.top + target.height * .075, width: right - left, height: target.height * .85 }), offset: .45 },
    { transform: indicator.style.transform },
  ], durationFor('scene'), '--ease-in-out');
}

function setResolved(resolved, message = messages[desktop.dataset.scene], animate = true) {
  const scene = document.getElementById(`scene-${desktop.dataset.scene}`);
  const primary = scene.querySelector('.demo-primary');
  const reset = scene.querySelector('.demo-reset:not(.demo-primary)');
  const actions = scene.querySelector('.notification-actions');
  const changed = (primary.dataset.resolved === 'true') !== resolved || transitions.has(primary);
  const previous = primary.getBoundingClientRect();
  const previousStyle = visualState(primary);
  const { backgroundColor, color, borderRadius } = getComputedStyle(primary);
  cancelTransition(primary);
  desktop.dataset.resolved = String(resolved);
  scene.dataset.resolved = String(resolved);
  scene.querySelector('.initial-state').setAttribute('aria-hidden', String(resolved));
  scene.querySelector('.success-state').setAttribute('aria-hidden', String(!resolved));
  actions.inert = resolved;
  reset.disabled = true;
  reset.setAttribute('aria-hidden', 'true');
  reset.style.visibility = 'hidden';
  primary.dataset.resolved = String(resolved);
  primary.dataset.demoAction = resolved ? 'reset' : 'complete';
  primary.classList.toggle('demo-reset', resolved);
  primary.innerHTML = resolved ? reset.innerHTML : primaryContent.get(scene);
  if (resolved) scene.append(primary);
  else actions.prepend(primary);
  if (changed && animate) {
    const target = primary.getBoundingClientRect();
    const targetStyle = getComputedStyle(primary);
    const quiet = motion.matches || desktop.dataset.instant === 'true';
    const animation = animateElement(primary, quiet ? [
      { opacity: .5 }, { opacity: 1 },
    ] : [
      { transform: `translate(${previous.left - target.left}px, ${previous.top - target.top}px) scale(${previous.width / target.width}, ${previous.height / target.height})`, opacity: previousStyle.opacity, backgroundColor, color, borderRadius },
      { transform: 'none', opacity: 1, backgroundColor: targetStyle.backgroundColor, color: targetStyle.color, borderRadius: targetStyle.borderRadius },
    ], durationFor('feedback'), '--ease-drawer');
    if (animation && !quiet) {
      const origin = document.createElement('span');
      const bounds = scene.getBoundingClientRect();
      origin.className = 'action-origin';
      origin.setAttribute('aria-hidden', 'true');
      origin.style.left = `${(previous.left - bounds.left - scene.clientLeft) / 16}rem`;
      origin.style.top = `${(previous.top - bounds.top - scene.clientTop) / 16}rem`;
      origin.style.width = `${previous.width / 16}rem`;
      origin.style.height = `${previous.height / 16}rem`;
      origin.addEventListener('click', (event) => primary.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: event.detail })));
      scene.append(origin);
    }
  }
  scene.querySelector('.success-state h3').textContent = message[0];
  scene.querySelector('.success-state p').textContent = message[1];
  scene.querySelector('.result-note').textContent = message[2];
}

function setScene(name, resolved = false) {
  const previousIndex = scenes.findIndex((scene) => scene.dataset.active === 'true');
  const nextIndex = scenes.findIndex((scene) => scene.id === `scene-${name}`);
  const changed = previousIndex !== nextIndex;
  const snapshots = changed ? scenes.map(visualState) : [];
  const direction = nextIndex > previousIndex ? 1 : -1;
  desktop.dataset.scene = name;
  for (const [index, scene] of scenes.entries()) {
    const active = scene.id === `scene-${name}`;
    scene.dataset.active = String(active);
    scene.setAttribute('aria-hidden', String(!active));
    scene.inert = !active;
    if (changed) {
      const quiet = motion.matches || desktop.dataset.instant === 'true';
      const current = snapshots[index];
      const start = quiet ? { opacity: current.opacity } : current;
      const end = quiet ? { opacity: active ? 1 : 0 } : { opacity: active ? 1 : 0, transform: active ? 'none' : `translateX(${-direction * 1.5}rem)` };
      if (active && Number(current.opacity) === 0 && !quiet) start.transform = `translateX(${direction * 1.5}rem)`;
      animateElement(scene, quiet ? [start, end] : active ? [
        start, { ...start, offset: .5 }, end,
      ] : [
        start, { ...end, offset: .3 }, end,
      ], durationFor('scene'), '--ease-in-out');
    }
  }
  for (const tab of tabs) {
    const active = tab.dataset.sceneButton === name;
    tab.setAttribute('aria-selected', String(active));
    tab.tabIndex = active ? 0 : -1;
  }
  setResolved(resolved, messages[name], !changed);
  positionIndicator(changed);
}

function pauseTimer() {
  if (timer === null) return;
  clearTimeout(timer);
  timer = null;
  remaining = Math.max(0, deadline - performance.now());
}

function syncPlayback() {
  const playing = requested && inView && !document.hidden;
  desktop.dataset.playing = String(playing);
  playButton.querySelector('.play-label').textContent = requested ? '暂停演示' : '播放演示';
  playButton.querySelector('.play-glyph').textContent = requested ? 'Ⅱ' : '▶';
  playButton.setAttribute('aria-label', requested ? '暂停演示' : '播放演示');
  if (!playing) {
    pauseTimer();
    return;
  }
  if (timer !== null) return;
  deadline = performance.now() + remaining;
  timer = setTimeout(() => {
    timer = null;
    frame = (frame + 1) % sequence.length;
    const next = sequence[frame];
    setScene(next.scene, next.resolved);
    remaining = next.hold;
    syncPlayback();
  }, remaining);
}

function stopForInteraction() {
  requested = false;
  desktop.dataset.autoplay = 'false';
  syncPlayback();
}

function selectManually(tab, keyboard) {
  stopForInteraction();
  desktop.dataset.instant = String(keyboard || motion.matches);
  frame = sequence.findIndex((item) => item.scene === tab.dataset.sceneButton);
  remaining = sequence[frame].hold;
  setScene(tab.dataset.sceneButton);
  status.textContent = '';
}

for (const tab of tabs) {
  tab.addEventListener('click', (event) => selectManually(tab, event.detail === 0));
  tab.addEventListener('keydown', (event) => {
    let index = tabs.indexOf(tab);
    if (event.key === 'ArrowRight') index = (index + 1) % tabs.length;
    else if (event.key === 'ArrowLeft') index = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === 'Home') index = 0;
    else if (event.key === 'End') index = tabs.length - 1;
    else return;
    event.preventDefault();
    selectManually(tabs[index], true);
    tabs[index].focus();
  });
}

desktop.addEventListener('pointerdown', stopForInteraction);
desktop.addEventListener('focusin', stopForInteraction);
for (const button of desktop.querySelectorAll('[data-demo-action]')) {
  button.disabled = false;
  button.addEventListener('click', (event) => {
    stopForInteraction();
    desktop.dataset.instant = String(event.detail === 0 || motion.matches);
    const action = button.dataset.demoAction;
    let message = messages[desktop.dataset.scene];
    if (action === 'decline') message = ['好，这次不执行。', '请求已拒绝，继续手头的工作。', '已拒绝 · 交互演示'];
    if (action === 'skip') message = ['好，这一轮不再提醒。', '什么时候休息，还是由你决定。', '跳过本次 · 交互演示'];
    const resolved = action !== 'reset';
    setResolved(resolved, message);
    frame = sequence.findIndex((item) => item.scene === desktop.dataset.scene) + Number(resolved);
    remaining = sequence[frame].hold;
    status.textContent = resolved ? `${message[0]} ${message[2]}` : '已重置当前演示。';
    // Keep keyboard focus inside the newly visible state, not its inert predecessor.
    const scene = button.closest('.demo-scene');
    const target = scene.querySelector('.demo-primary');
    target.focus({ preventScroll: true });
  });
}

playButton.addEventListener('click', (event) => {
  requested = !requested;
  desktop.dataset.instant = String(event.detail === 0 || motion.matches);
  desktop.dataset.autoplay = 'true';
  syncPlayback();
});
document.addEventListener('visibilitychange', syncPlayback);
motion.addEventListener('change', () => {
  for (const element of transitions.keys()) cancelTransition(element);
  desktop.dataset.instant = String(motion.matches);
  if (motion.matches) {
    stopForInteraction();
    desktop.dataset.entered = 'true';
    for (const element of document.querySelectorAll('.reveal-pending')) element.classList.add('is-visible');
  }
  positionIndicator(false);
});

setScene('agent');
desktop.dataset.instant = String(motion.matches);
desktop.dataset.autoplay = String(requested);
toolbar.hidden = false;
positionIndicator(false);
window.addEventListener('resize', () => {
  for (const element of transitions.keys()) cancelTransition(element);
  positionIndicator(false);
});
if (document.fonts) document.fonts.ready.then(() => positionIndicator(false));

if ('IntersectionObserver' in window) {
  desktop.dataset.entered = String(motion.matches);
  const demoObserver = new IntersectionObserver((entries) => {
    inView = entries[0].isIntersecting && entries[0].intersectionRatio >= .25;
    if (inView && desktop.dataset.entered === 'false') {
      const stack = document.querySelector('.notification-stack');
      const start = visualState(stack);
      desktop.dataset.entered = 'true';
      animateElement(stack, [start, { opacity: 1, transform: 'none' }], durationFor('scene'));
    }
    syncPlayback();
  }, { threshold: .25 });
  demoObserver.observe(desktop);

  const revealObserver = new IntersectionObserver((entries, observer) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      entry.target.classList.add('is-visible');
      observer.unobserve(entry.target);
    }
  }, { threshold: .12, rootMargin: '0px 0px -4% 0px' });
  for (const element of document.querySelectorAll('[data-reveal]')) {
    if (!motion.matches) element.classList.add('reveal-pending');
    revealObserver.observe(element);
  }

  const story = document.querySelector('.story-visual');
  const shots = Array.from(document.querySelectorAll('[data-shot]'));
  const dots = Array.from(document.querySelectorAll('[data-dot]'));
  const visibility = new Map();
  const storyObserver = new IntersectionObserver((entries) => {
    for (const entry of entries) visibility.set(entry.target, entry.intersectionRatio);
    const best = Array.from(visibility).sort((a, b) => b[1] - a[1])[0];
    if (!best || best[1] === 0) return;
    const name = best[0].dataset.step;
    story.dataset.story = name;
    for (const shot of shots) shot.dataset.active = String(shot.dataset.shot === name);
    for (const dot of dots) dot.dataset.active = String(dot.dataset.dot === name);
  }, { rootMargin: '-25% 0px -25% 0px', threshold: [0, .25, .5, .75, 1] });
  for (const step of document.querySelectorAll('[data-step]')) storyObserver.observe(step);
} else {
  // Without visibility observation, only play when explicitly requested.
  inView = true;
  requested = false;
  desktop.dataset.autoplay = 'false';
}

syncPlayback();
