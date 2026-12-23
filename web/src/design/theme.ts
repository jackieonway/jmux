export type Theme = "dark" | "light" | "system";
const media = matchMedia("(prefers-color-scheme: dark)");
function tint() {
  const theme = document.documentElement.dataset.theme;
  document.querySelector<HTMLMetaElement>("meta[name=theme-color]")!.content = (
    theme ? theme === "dark" : media.matches
  )
    ? "#0b1220"
    : "#f6fafb";
}
export function appearance(theme: Theme) {
  try {
    localStorage.setItem("jmux.ui.theme", theme);
  } catch {}
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  tint();
}
media.addEventListener("change", tint);
tint();
