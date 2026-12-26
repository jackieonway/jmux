import tailwind from "@tailwindcss/vite";
export default {
  plugins: [tailwind()],
  publicDir: "public",
  build: {
    rolldownOptions: {
      output: {
        // Some proxies do not serve .mjs as a JavaScript module.
        assetFileNames: (asset) =>
          asset.names.some((name) => name.endsWith(".mjs"))
            ? "assets/[name]-[hash].js"
            : "assets/[name]-[hash][extname]",
      },
    },
  },
};
