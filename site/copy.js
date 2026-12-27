// A Copy button on each command. The examples have none, since they have to be filled in first.
for (const block of document.querySelectorAll("pre:not([data-example])")) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Copy";
    button.addEventListener("click", async () => {
        try {
            await navigator.clipboard.writeText(block.querySelector("code").textContent);
            button.textContent = "Copied";
        } catch {
            button.textContent = "Select it to copy";
        }
        setTimeout(() => { button.textContent = "Copy"; }, 2000);
    });
    const box = document.createElement("div");
    box.className = "command";
    block.replaceWith(box);
    box.append(block, button);
}
