const statusLine = document.querySelector("[role=status]");
async function request(message) {
    try {
        statusLine.textContent = await chrome.runtime.sendMessage(message);
    } catch {
        statusLine.textContent = "Pairing failed. Check the host registration and pairing code.";
    }
}
document.querySelector("form").onsubmit = event => {
    event.preventDefault();
    const input = document.querySelector("input");
    request({pair: input.value});
    input.value = "";
};
document.querySelector("#stop").onclick = () => request({stop: true});
request({status: true});
