// Holds YouTube's own player, and passes messages between it and ZOFIO's window.
// The messages are described in zofio-core/src/youtube.rs.
'use strict';

const APP = [
  'tauri://localhost', // macOS and Linux
  'http://tauri.localhost', // Windows and Android
  'http://localhost:1420', // while developing
];
const APP_ID = 'https://com.sifat.dev.zofio';
const API = 'https://www.youtube.com/iframe_api';
/** Milliseconds between reports of the position. */
const REPORT_EVERY = 500;
/** Milliseconds that a video or YouTube itself may take to begin. */
const PATIENCE = 8000;

/** YouTube's player, as soon as it can be used. */
let player = null;
/** The id of the video that should play. */
let video = null;
/** Where in it to begin, in seconds. */
let beginning = 0;
/** Between asking for a video and its first sound, YouTube reports states that mean nothing. */
let isLoading = false;
let isConnecting = false;
let patience = 0;

function tell(event, details) {
  parent.postMessage({ event, video, ...details }, '*');
}

/** Gets YouTube's script, which then calls onYouTubeIframeAPIReady. */
function connect() {
  if (isConnecting) return;
  isConnecting = true;
  const script = document.createElement('script');
  script.src = API;
  script.onerror = () => {
    script.remove();
    isConnecting = false;
    if (video) tell('unreachable');
  };
  document.head.append(script);
}

window.onYouTubeIframeAPIReady = () => {
  const made = new YT.Player('player', {
    width: '100%',
    height: '100%',
    playerVars: {
      playsinline: 1,
      rel: 0,
      // ZOFIO has its own buttons, so only the cover is left.
      controls: 0,
      disablekb: 1,
      fs: 0,
      iv_load_policy: 3,
      origin: location.origin,
      widget_referrer: APP_ID,
    },
    events: {
      onReady: () => {
        player = made;
        if (new URLSearchParams(location.search).has('muted')) player.mute();
        if (video) start();
      },
      onStateChange: ({ data }) => changed(data),
      onError: ({ data }) => {
        clearTimeout(patience);
        if (video) tell('failed', { code: data });
      },
      onAutoplayBlocked: () => wait(),
    },
  });
};

function changed(state) {
  if (!video) return;
  const { PLAYING, PAUSED, ENDED } = YT.PlayerState;
  if (state === PLAYING) {
    clearTimeout(patience);
    isLoading = false;
    tell('playing');
    report();
  } else if (state === PAUSED && !isLoading) {
    tell('paused');
  } else if (state === ENDED && !isLoading) {
    tell('ended');
  }
}

/** Some systems play nothing until the user has touched the video. */
function wait() {
  clearTimeout(patience);
  if (video && isLoading) tell('waiting');
}

function start() {
  player.loadVideoById({ videoId: video, startSeconds: beginning });
}

function report() {
  tell('time', { position: player.getCurrentTime(), duration: player.getDuration() });
}

const commands = {
  load(command) {
    video = command.video;
    beginning = command.start;
    isLoading = true;
    clearTimeout(patience);
    patience = setTimeout(() => {
      if (!player) tell('unreachable');
      else if ([YT.PlayerState.CUED, -1].includes(player.getPlayerState())) wait();
    }, PATIENCE);
    if (player) start();
    else connect();
  },
  play: () => player?.playVideo(),
  pause: () => player?.pauseVideo(),
  seek: ({ seconds }) => player?.seekTo(seconds, true),
  stop() {
    video = null;
    clearTimeout(patience);
    player?.stopVideo();
  },
};

addEventListener('message', ({ source, origin, data }) => {
  // YouTube's player sends messages too. Its own script takes care of those.
  if (source === parent && APP.includes(origin)) commands[data?.do]?.(data);
});

setInterval(() => {
  if (player && video && player.getPlayerState() === YT.PlayerState.PLAYING) report();
}, REPORT_EVERY);

connect();
tell('ready');
