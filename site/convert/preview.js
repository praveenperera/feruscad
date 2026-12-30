// only read checked artifacts from the two FerusCAD mesh writers
export function triangles(bytes, format) {
  return mesh(bytes, format).points;
}

function mesh(bytes, format) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (format === "stl") {
    const points = new Float32Array(view.getUint32(80, true) * 9);
    for (let i = 0, base = 96; i < points.length; i += 9, base += 50) {
      for (let j = 0; j < 9; j++) points[i + j] = view.getFloat32(base + j * 4, true);
    }
    return { points };
  }
  if (format !== "glb") throw new Error("3D preview is not available for this file.");

  // the exchange writer flattens groups, sharing indexed meshes across rigid placements
  const end = 20 + view.getUint32(12, true);
  const scene = JSON.parse(new TextDecoder().decode(bytes.subarray(20, end)));
  function accessor(id, width) {
    const a = scene.accessors[id];
    const offset = scene.bufferViews[a.bufferView].byteOffset + a.byteOffset;
    const Type = { 5123: Uint16Array, 5125: Uint32Array, 5126: Float32Array }[a.componentType];
    return new Type(bytes.buffer, bytes.byteOffset + end + 8 + offset, width * a.count);
  }
  const colors = scene.materials.map(material => {
    const rgb = material.pbrMetallicRoughness.baseColorFactor.slice(0, 3);
    return rgb.map(v => Math.round(255 * (v <= .0031308 ? 12.92*v : 1.055*v**(1/2.4) - .055)));
  });
  const meshes = scene.meshes.map(m => m.primitives.map(p => ({
    color: colors[p.material],
    positions: accessor(p.attributes.POSITION, 3),
    indices: accessor(p.indices, 1),
  })));
  const parts = scene.nodes.filter(node => node.mesh !== undefined);
  let count = 0;
  for (const part of parts) for (const p of meshes[part.mesh]) count += p.indices.length;
  const points = new Float32Array(count * 3);
  const paint = new Uint8Array(count);
  let next = 0;
  for (const part of parts) {
    const [a, b, c, w] = part.rotation || [0, 0, 0, 1];
    const [dx, dy, dz] = part.translation || [0, 0, 0];
    for (const { positions, indices, color } of meshes[part.mesh]) {
      for (let i = 0; i < indices.length; i += 3) paint.set(color, next / 3 + i);
      for (const index of indices) {
        const x = positions[index * 3], y = positions[index * 3 + 1], z = positions[index * 3 + 2];
        // rotate by the node quaternion, then return to Z up
        const u = 2 * (b*z - c*y), v = 2 * (c*x - a*z), t = 2 * (a*y - b*x);
        points[next++] = x + w*u + b*t - c*v + dx;
        points[next++] = -(z + w*t + a*v - b*u + dz);
        points[next++] = y + w*v + c*u - a*t + dy;
      }
    }
  }
  return { points, paint };
}

const FIRST_TURN = -.65, FIRST_TILT = .5;

function orbit(canvas, { points, paint }) {
  const low = [Infinity, Infinity, Infinity], high = low.map(v => -v);
  for (let i = 0; i < points.length; i++) {
    const axis = i % 3;
    low[axis] = Math.min(low[axis], points[i]);
    high[axis] = Math.max(high[axis], points[i]);
  }
  const center = low.map((v, i) => (v + high[i]) / 2);
  const diagonal = Math.hypot(...low.map((v, i) => high[i] - v));
  for (let i = 0; i < points.length; i++) points[i] = (points[i] - center[i % 3]) / diagonal;

  // how far the parts go sideways and upward from the middle, as fit() shows them
  const ca = Math.cos(FIRST_TURN), sa = Math.sin(FIRST_TURN), cb = Math.cos(FIRST_TILT), sb = Math.sin(FIRST_TILT);
  let wide = 0, tall = 0;
  for (let i = 0; i < points.length; i += 3) {
    const x = points[i], y = points[i+1];
    wide = Math.max(wide, Math.abs(x*ca - y*sa));
    tall = Math.max(tall, Math.abs(points[i+2]*cb + (x*sa + y*ca)*sb));
  }

  const context = canvas.getContext("2d");
  const face = new Float64Array(9);
  let image, depth;
  return (turn, tilt, zoom) => {
    const ratio = Math.min(2, devicePixelRatio);
    const width = Math.round(canvas.clientWidth * ratio), height = Math.round(canvas.clientHeight * ratio);
    if (!width || !height) return;
    if (!image || width !== canvas.width || height !== canvas.height) {
      canvas.width = width;
      canvas.height = height;
      image = context.createImageData(width, height);
      depth = new Float32Array(width * height);
    }
    image.data.fill(0);
    depth.fill(-Infinity);
    // the first angle fills the view, but no closer than what turning a long part around needs
    const whole = Math.min(width, height);
    const scale = zoom * Math.min(1.2 * whole, .45 * width / wide, .45 * height / tall);
    const ca = Math.cos(turn), sa = Math.sin(turn), cb = Math.cos(tilt), sb = Math.sin(tilt);
    for (let i = 0; i < points.length; i += 9) {
      for (let j = 0; j < 9; j += 3) {
        const x = points[i+j], y = points[i+j+1], z = points[i+j+2];
        const side = x*sa + y*ca;
        face[j] = width/2 + scale * (x*ca - y*sa);
        face[j+1] = height/2 - scale * (z*cb + side*sb);
        face[j+2] = scale * (z*sb - side*cb);
      }
      raster(face, image, depth, paint, i / 3);
    }
    context.putImageData(image, 0, 0);
  };
}

// a depth buffer keeps overlapping parts in order even when their triangles intersect
function raster(face, { width, height, data }, depth, paint, offset) {
  const [x, y, z, x1, y1, z1, x2, y2, z2] = face;
  const a = x1-x, b = y1-y, c = z1-z, d = x2-x, e = y2-y, f = z2-z;
  const area = a*e - b*d;
  if (area >= 0) return;
  const left = Math.max(0, Math.ceil(Math.min(x, x1, x2)));
  const right = Math.min(width-1, Math.max(x, x1, x2));
  const top = Math.max(0, Math.ceil(Math.min(y, y1, y2)));
  const bottom = Math.min(height-1, Math.max(y, y1, y2));
  const nx = c*e - b*f, ny = a*f - c*d;
  const light = (-.4*nx - .65*ny - .65*area) / Math.hypot(nx, ny, area);
  const shade = 105 + 94 * light;
  const brightness = .68 + .32 * light;
  const red = paint ? paint[offset] * brightness : shade;
  const green = paint ? paint[offset+1] * brightness : shade + 17;
  const blue = paint ? paint[offset+2] * brightness : shade + 36;
  for (let row = top; row <= bottom; row++) {
    for (let col = left; col <= right; col++) {
      const u = (col-x)*e - (row-y)*d, v = (row-y)*a - (col-x)*b;
      if (u > 0 || v > 0 || u+v < area) continue;
      const at = row*width + col;
      const distance = z + (u*c + v*f) / area;
      if (distance <= depth[at]) continue;
      depth[at] = distance;
      data[4*at] = red;
      data[4*at+1] = green;
      data[4*at+2] = blue;
      data[4*at+3] = 255;
    }
  }
}

const EDGE = .015;

// the writer uses physical widths for machining. Only the image copy uses screen pixels
function drawingImage(bytes) {
  const svg = new DOMParser().parseFromString(new TextDecoder().decode(bytes), "image/svg+xml");
  for (const shape of svg.querySelectorAll("path, circle, line")) {
    shape.setAttribute("vector-effect", "non-scaling-stroke");
    shape.setAttribute("stroke-width", "2");
    shape.setAttribute("stroke", "#1c1f26");
  }
  // a line on the edge of the page is half outside of it; pad by the larger axis so thin strips stay unclipped
  const root = svg.documentElement;
  const box = root.viewBox.baseVal;
  if (box.width > 0 || box.height > 0) {
    const pad = Math.max(box.width, box.height) * EDGE;
    const width = box.width + 2 * pad;
    const height = box.height + 2 * pad;
    const px = 1000 / Math.max(width, height);
    root.setAttribute("viewBox", [box.x - pad, box.y - pad, width, height].join(" "));
    root.setAttribute("width", String(width * px));
    root.setAttribute("height", String(height * px));
  }
  return new XMLSerializer().serializeToString(svg);
}

export function preview(view, format, bytes, localUrl, previewFormat = format) {
  const drawing = format === "svg" || format === "dxf";
  view.classList.toggle("drawing", drawing);
  const surface = document.createElement(drawing ? "img" : "canvas");
  surface.setAttribute("aria-label", "Converted " + format.toUpperCase());
  view.replaceChildren(surface);
  let render;
  if (drawing) {
    surface.alt = "Converted drawing";
    surface.draggable = false;
    surface.src = localUrl(drawingImage(bytes), "image/svg+xml");
    render = (x, y, zoom) => { surface.style.transform = `translate(${x}px,${y}px) scale(${zoom * .9})`; };
  } else {
    render = orbit(surface, mesh(bytes, previewFormat));
  }
  let x, y, zoom, drag, frame;
  function draw() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => render(x, y, zoom));
  }
  function fit() {
    x = drawing ? 0 : FIRST_TURN;
    y = drawing ? 0 : FIRST_TILT;
    zoom = 1;
    draw();
  }
  function magnify(factor) {
    zoom = Math.min(12, Math.max(.2, zoom * factor));
    draw();
  }
  const observer = new ResizeObserver(draw);
  observer.observe(view);
  const events = new AbortController();
  const options = { signal: events.signal };
  document.getElementById("fit").addEventListener("click", fit, options);
  document.getElementById("in").addEventListener("click", () => magnify(1.25), options);
  document.getElementById("out").addEventListener("click", () => magnify(.8), options);
  view.addEventListener("wheel", event => {
    event.preventDefault();
    magnify(Math.exp(-event.deltaY * .002));
  }, { ...options, passive: false });
  view.addEventListener("pointerdown", event => {
    view.setPointerCapture(event.pointerId);
    drag = event;
  }, options);
  view.addEventListener("lostpointercapture", () => { drag = null; }, options);
  view.addEventListener("pointermove", event => {
    if (drag?.pointerId !== event.pointerId) return;
    x += (event.clientX - drag.clientX) * (drawing ? 1 : .01);
    y += (event.clientY - drag.clientY) * (drawing ? 1 : .01);
    drag = event;
    draw();
  }, options);
  fit();
  return () => {
    observer.disconnect();
    events.abort();
    cancelAnimationFrame(frame);
  };
}
