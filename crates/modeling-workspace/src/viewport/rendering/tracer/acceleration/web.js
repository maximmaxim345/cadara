import init, { serve_bvh } from "GLUE";

let ready;
self.onmessage = ({ data }) => {
  if (!ready) {
    ready = init({ module_or_path: data });
    return;
  }
  ready
    .then(() => serve_bvh(...data))
    .then(([roots, words]) => {
      self.postMessage([roots, words], [roots.buffer, words.buffer]);
    })
    .catch((error) => self.postMessage(String(error)));
};
