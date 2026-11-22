import { defineConfig } from 'astro/config';
export default defineConfig({
  base: "/docs",
  site: "https://example.test",
  srcDir: "./website",
  trailingSlash: "always"
});
