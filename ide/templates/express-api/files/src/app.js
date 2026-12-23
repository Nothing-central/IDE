import express from "express";

export function createApp() {
  const app = express();
  app.use(express.json());

  app.get("/", (_req, res) => {
    res.json({
      name: "{{name}}",
      description: "{{description}}",
      endpoints: ["/health", "/hello/:name"],
    });
  });

  app.get("/health", (_req, res) => {
    res.json({ status: "ok" });
  });

  app.get("/hello/:name", (req, res) => {
    res.json({ message: `Hello, ${req.params.name}!` });
  });

  app.use((_req, res) => {
    res.status(404).json({ error: "Not found" });
  });

  return app;
}
