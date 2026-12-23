for (const box of document.querySelectorAll('.copy')) {
  const button = box.querySelector('button');
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(box.querySelector('code').textContent);
      button.textContent = 'Copied';
    } catch {
      getSelection().selectAllChildren(box.querySelector('code'));
      button.textContent = 'Press ⌘C';
    }
    setTimeout(() => { button.textContent = 'Copy'; }, 2000);
  });
}

const video = document.querySelector('video');
const pause = document.querySelector('.pause');
const label = () => { pause.textContent = video.paused ? 'Play video' : 'Pause video'; };
pause.hidden = false;
video.addEventListener('play', label);
video.addEventListener('pause', label);
pause.addEventListener('click', () => (video.paused ? video.play() : video.pause()));
if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
  video.removeAttribute('autoplay');
  video.pause();
}
label();
