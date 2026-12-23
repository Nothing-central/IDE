import "./style.css";

let count = 0;
const button = document.querySelector("#counter");
const output = document.querySelector("#output");

button.addEventListener("click", () => {
  count += 1;
  button.textContent = `Count: ${count}`;
  output.textContent = count === 1 ? "Clicked once." : `Clicked ${count} times.`;
});
