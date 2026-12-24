import init, { serve_measure } from "GLUE";

self.onmessage = async ({ data: [module, question] }) => {
  try {
    await init({ module_or_path: module });
  } catch {
    self.postMessage(null);
    return;
  }
  try {
    self.postMessage(serve_measure(question));
  } catch (error) {
    self.postMessage(String(error));
  }
};
