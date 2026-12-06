import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { JSONObject, JSONValue } from "../../../../shared/session/json-value.ts";
import { isBinding, type A2UIComponent } from "../../../../shared/genui/a2ui/messages.ts";
import { readPointer, writePointer } from "../../../../shared/genui/a2ui/pointer.ts";
import { Badge, Skeleton, Text, VStack } from "../../designsystem/ui/index.ts";
import { ROOT_COMPONENT_ID, childIDs, type A2UISurface } from "../../../../shared/genui/a2ui/surface.ts";
import "./a2ui.css";
import { errorMessage } from "../../../../shared/strings.ts";

export interface A2UIRenderContext {
  surface: A2UISurface;
  dataModel: JSONObject;
  read(value: JSONValue | undefined): JSONValue | undefined;
  bound(component: A2UIComponent): JSONValue | undefined;
  bind(component: A2UIComponent, value: JSONValue | undefined): void;
  child(id: string): ReactNode;
  children(component: A2UIComponent): ReactNode[];
  press(componentID: string): void;
  locked: boolean;
  busy: boolean;
  pressing: string | undefined;
}

export type A2UIRenderer = (props: { component: A2UIComponent; ctx: A2UIRenderContext }) => ReactNode;
export type A2UIRegistry = Readonly<Record<string, A2UIRenderer>>;

const SurfaceContext = createContext<A2UIRenderContext | null>(null);

export function useA2UIContext(): A2UIRenderContext {
  const context = useContext(SurfaceContext);
  if (context === null) throw new Error("A2UI 부품은 A2UISurfaceView 안에서만 그린다");
  return context;
}

function Unknown(props: { component: A2UIComponent }) {
  return <Badge className="a2ui-unknown" variant="neutral" label={props.component.component} />;
}

export function A2UISurfaceView(props: {
  surface: A2UISurface;
  registry: A2UIRegistry;
  locked?: boolean;
  streaming?: boolean;
  onAction?: (componentID: string, dataModel: JSONObject) => Promise<void> | void;
}) {
  const { surface, registry } = props;
  const [dataModel, setDataModel] = useState<JSONObject>(surface.dataModel);
  const [pressing, setPressing] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const serverModel = JSON.stringify(surface.dataModel);
  const lastServerModel = useRef(serverModel);
  useEffect(() => {
    if (lastServerModel.current === serverModel) return;
    lastServerModel.current = serverModel;
    setDataModel(surface.dataModel);
  }, [serverModel, surface.dataModel]);

  const locked = props.locked === true;
  const busy = props.streaming === true || pressing !== undefined;
  const onAction = props.onAction;
  const dataRef = useRef(dataModel);
  dataRef.current = dataModel;

  const press = useCallback((componentID: string) => {
    if (locked || onAction === undefined) return;
    setFailure(undefined);
    setPressing(componentID);
    Promise.resolve(onAction(componentID, dataRef.current))
      .catch((error: unknown) => setFailure(errorMessage(error)))
      .finally(() => setPressing(undefined));
  }, [locked, onAction]);

  const context = useMemo<A2UIRenderContext>(() => {
    const visiting = new Set<string>();
    const render = (id: string): ReactNode => {
      const component = surface.components[id];
      if (component === undefined) return props.streaming ? <Skeleton key={id} className="a2ui-pending" width="60%" height={14} /> : null;
      if (visiting.has(id)) return null;
      visiting.add(id);
      const Renderer = registry[component.component];
      const node = Renderer === undefined ? <Unknown key={id} component={component} /> : <Renderer key={id} component={component} ctx={context} />;
      visiting.delete(id);
      return node;
    };
    const context: A2UIRenderContext = {
      surface, dataModel, locked, busy, pressing,
      read: (value) => (isBinding(value) ? readPointer(dataModel, value.path) : value),
      bound: (component) => (isBinding(component.value) ? readPointer(dataModel, component.value.path) : undefined),
      bind: (component, value) => {
        if (locked || !isBinding(component.value)) return;
        const path = component.value.path;
        setDataModel((current) => writePointer(current, path, value) as JSONObject);
      },
      child: render,
      children: (component) => childIDs(component).map(render),
      press,
    };
    return context;
  }, [surface, registry, dataModel, locked, busy, pressing, press, props.streaming]);

  return (
    <SurfaceContext.Provider value={context}>
      <VStack className="a2ui-surface" gap={3} data-locked={locked || undefined} data-streaming={props.streaming || undefined}>
        {context.child(ROOT_COMPONENT_ID)}
        {failure !== undefined && <Text type="supporting" as="div" className="a2ui-failure selectable">{failure}</Text>}
      </VStack>
    </SurfaceContext.Provider>
  );
}
