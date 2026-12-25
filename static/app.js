// Searches while typing. Without JavaScript the form works as usual.
const results = document.querySelector("#results");
const form = document.querySelector("form.search");

if (results && form) {
  let timer, request;

  const search = async () => {
    request?.abort();
    request = new AbortController();
    const query = new URLSearchParams(new FormData(form));
    try {
      const response = await fetch(`/packages?${query}&part=true`, { signal: request.signal });
      if (!response.ok) return;
      results.innerHTML = await response.text();
      history.replaceState(null, "", `/packages?${query}`);
    } catch (error) {
      if (error.name !== "AbortError") form.submit();
    }
  };

  form.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(search, 120);
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    clearTimeout(timer);
    search();
  });
}
