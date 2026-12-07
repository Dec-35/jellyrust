// Global UI mode. TV mode = fullscreen, larger UI, controller-first.
let tv = $state(false);
// Video is drawn under the (now see-through) window by embedded mpv.
let playing = $state(false);

export const ui = {
  get tv() {
    return tv;
  },
  set tv(v: boolean) {
    tv = v;
    document.documentElement.classList.toggle("tv", v);
  },
  get playing() {
    return playing;
  },
  set playing(v: boolean) {
    playing = v;
    document.documentElement.classList.toggle("playing", v);
  },
};

// Bumped when playback stops so views re-fetch resume points / watched state.
let dataVersion = $state(0);

export const data = {
  get version() {
    return dataVersion;
  },
  invalidate() {
    dataVersion++;
  },
};
