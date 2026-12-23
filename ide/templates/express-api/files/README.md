# {{name}}

{{description}}

Written by {{author}} with Nothing IDE.

## Run

```sh
npm start
# or from the IDE Run button (starts: node src/server.js)
```

Routes:

- `GET /`: service info
- `GET /health`: `{"status":"ok"}`
- `GET /hello/:name`: greeting

Set `PORT` to change the port (default 3000).
