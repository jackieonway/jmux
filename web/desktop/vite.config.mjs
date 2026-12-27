import tailwind from "@tailwindcss/vite";
export default {
  root: "desktop",
  publicDir: false,
  plugins: [tailwind()],
  build: { outDir: "../desktop-dist", emptyOutDir: true },
};
