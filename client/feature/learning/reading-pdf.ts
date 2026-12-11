import { GlobalWorkerOptions, TextLayer, getDocument } from "pdfjs-dist";
import workerURL from "pdfjs-dist/build/pdf.worker.min.mjs?url";

GlobalWorkerOptions.workerSrc = workerURL;

export { TextLayer, getDocument };
