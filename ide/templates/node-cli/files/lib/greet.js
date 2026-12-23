export function greet(name, { upper = false, shout = false } = {}) {
  let message = `Hello, ${name}!`;
  if (upper) message = message.toUpperCase();
  if (shout) message += "!";
  return message;
}

export function parseArgs(argv) {
  const flags = {};
  const positional = [];
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--help" || arg === "-h") {
      flags.help = true;
    } else if (arg === "--version" || arg === "-v") {
      flags.version = true;
    } else if (arg.startsWith("--")) {
      flags[arg.slice(2)] = true;
    } else {
      positional.push(arg);
    }
  }
  return { flags, positional };
}
