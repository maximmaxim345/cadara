import init, { serve_image } from "GLUE";

self.onmessage = async ({ data: [module, file, maxSize] }) => {
  try {
    await init({ module_or_path: module });
  } catch {
    self.postMessage(null);
    return;
  }
  try {
    const reply = serve_image(file, maxSize);
    self.postMessage(reply, reply.slice(2).map((level) => level.buffer));
  } catch (error) {
    self.postMessage(String(error));
  }
};
