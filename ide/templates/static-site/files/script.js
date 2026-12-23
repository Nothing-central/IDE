let clicks = 0;
const button = document.getElementById("clicker");
const output = document.getElementById("output");

button.addEventListener("click", () => {
  clicks += 1;
  output.textContent = clicks === 1 ? "Clicked once." : `Clicked ${clicks} times.`;
});
