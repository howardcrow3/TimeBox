const line = document.getElementById("state");
async function look() {
  let state = "waiting";
  try {
    state = (await (await fetch("/oauth/status")).json()).state;
  } catch {
    // Offline for a moment: keep looking.
  }
  if (state === "approved") {
    line.textContent = "Approved. Going back now.";
    location.replace("/oauth/finish");
  } else if (state === "gone") {
    line.textContent = "This code has run out. Connect again from the AI service.";
  } else {
    setTimeout(look, 2000);
  }
}
look();
