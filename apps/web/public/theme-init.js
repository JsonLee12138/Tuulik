(function () {
  try {
    var storageKey = "tuulik.theme.preference";
    var preference = window.localStorage.getItem(storageKey);
    var prefersDark =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-color-scheme: dark)").matches;
    var isDark = preference === "dark" || (preference !== "light" && prefersDark);
    var root = document.documentElement;
    root.classList.toggle("dark", isDark);
    root.style.colorScheme = isDark ? "dark" : "light";
  } catch {
    // Ignore restricted storage or non-browser environments.
  }
})();
