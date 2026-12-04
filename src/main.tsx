import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import Editor from "./editor";
import Overlay from "./overlay";
import Settings from "./settings";
import Stack from "./stack";
import Widget from "./widget";
import "./tokens.css";
import "./index.css";

const surface = new URLSearchParams(window.location.search).get("surface");
// Un seul bundle sert toutes les fenêtres : les règles de page (html, body) se bornent à leur
// surface par cet attribut, sinon celles du widget coupent le défilement de Réglages.
document.documentElement.dataset.surface = surface ?? "main";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {surface === "overlay" ? (
      <Overlay />
    ) : surface === "widget" ? (
      <Widget />
    ) : surface === "editor" ? (
      <Editor />
    ) : surface === "settings" ? (
      <Settings />
    ) : surface === "stack" ? (
      <Stack />
    ) : (
      <App />
    )}
  </React.StrictMode>,
);
