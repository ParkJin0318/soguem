import { useRef, useState, type RefObject } from "react";
import { useResize } from "../use-resize.ts";

export function useWidth<T extends HTMLElement>(): [RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(0);
  useResize(ref, (element) => setWidth(element.clientWidth));
  return [ref, width];
}
