import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { loadQueue } from "./features/downloads/storage";

const initialQueue = loadQueue();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App initialQueue={initialQueue} />
  </React.StrictMode>,
);
