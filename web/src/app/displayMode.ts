const standalone = matchMedia("(display-mode: standalone)");
const fullscreen = matchMedia("(display-mode: fullscreen)");

export function inInstalledWindow() {
  return !!(navigator as Navigator & { standalone?: boolean }).standalone ||
    standalone.matches || fullscreen.matches || matchMedia("(display-mode: minimal-ui)").matches;
}
