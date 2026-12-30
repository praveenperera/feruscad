  // What the page computes without a screen, so that a test can run it by itself. Nothing in here touches the document
  var FCAD = (function () {
    "use strict";

    var AXES = "xyz";

    function clamp(value, low, high) {
      return Math.max(low, Math.min(high, value));
    }

    // ---- the state behind the # of an address

    function decoded(text) {
      // a stray % is no reason to lose the rest
      try { return decodeURIComponent(text); } catch (e) { return text; }
    }

    // names go apart at the commas between them first, so an encoded comma inside of one stays in it
    function namesOf(text) {
      return text.split(",").filter(function (own) { return own !== ""; }).map(decoded);
    }

    function numberOf(text) {
      return Number.isFinite(Number(text)) && /^[+-]?(\d+\.?\d*|\.\d+)$/.test(text) ? Number(text) : null;
    }

    var LOOKS = ["iso", "front", "back", "left", "right", "top", "bottom"];

    function readHash(hash) {
      var out = {};
      hash.replace(/^#/, "").split("&").forEach(function (pair) {
        var cut = pair.indexOf("=");
        if (cut < 0) return;
        var key = decoded(pair.slice(0, cut)).toLowerCase(), text = pair.slice(cut + 1);
        if (key === "hide" || key === "ghost") {
          var names = namesOf(text);
          if (names.length) out[key] = (out[key] || []).concat(names);
        } else if (key === "view") {
          namesOf(text).forEach(function (own) {
            own = own.trim().toLowerCase();
            var plate = /^plate(?:-(\d+))?$/.exec(own);
            if (own === "assembled") out.mode = "assembled";
            else if (plate) {
              out.mode = "plate";
              if (plate[1]) out.plate = Number(plate[1]);
            } else if (LOOKS.indexOf(own) >= 0) out.look = own;
          });
        } else if (key === "cut") {
          var parts = /^([+-]?)([xyz])(?::(.+))?$/.exec(decoded(text).trim().toLowerCase());
          if (!parts) return;
          // unsigned cuts in old links are coordinates in millimeters
          if (!parts[1] && parts[3] && !parts[3].endsWith("%")) {
            var position = numberOf(parts[3].replace(/mm$/, ""));
            if (position !== null) out.cut = { axis: AXES.indexOf(parts[2]), at: position };
            return;
          }
          var share = parts[3] === undefined ? 50 : numberOf(parts[3].replace(/%$/, ""));
          if (share === null) return;
          out.cut = {
            axis: AXES.indexOf(parts[2]),
            // the side that stays. Without one it is the side behind the plane, as somebody sees it
            keeps: parts[1] || null,
            percent: clamp(share, 0, 100)
          };
        } else if (key === "explode") {
          var value = decoded(text);
          var percent = numberOf(value.replace(/%$/, ""));
          if (percent !== null && percent >= 0) {
            out.explode = !value.endsWith("%") && percent <= 1 ? percent * 100 : Math.min(percent, 100);
          }
        } else if (key === "up") {
          if (text === "y" || text === "z") out.up = text;
        } else if (key === "dims") {
          if (text === "on") out.dims = true;
        } else if (key === "track") {
          var track = /^(\d+)(?::(.+))?$/.exec(decoded(text));
          var at = track && track[2] !== undefined ? numberOf(track[2]) : 0;
          if (track && Number(track[1]) > 0 && at !== null) {
            out.track = { number: Number(track[1]), percent: clamp(at, 0, 100) };
          }
        }
      });
      return out;
    }

    function short(number) {
      return String(Math.round(number * 10) / 10);
    }

    // the shortest text that `readHash` reads back. What is as it always starts stays out
    function writeHash(own) {
      var out = [];
      var view = [];
      if (own.mode === "plate") view.push(own.plate ? "plate-" + own.plate : "plate");
      if (own.look && own.look !== "iso") view.push(own.look);
      if (view.length) out.push("view=" + view.join(","));
      if (own.up === "y") out.push("up=y");
      if (own.cut) {
        var position = own.cut.at === undefined ? short(own.cut.percent) + (own.cut.keeps ? "" : "%") : own.cut.at + "mm";
        out.push("cut=" + (own.cut.keeps || "") + AXES[own.cut.axis] + ":" + position);
      }
      if (own.explode > 0) out.push("explode=" + short(own.explode) + "%");
      if (own.dims) out.push("dims=on");
      if (own.track) out.push("track=" + own.track.number + ":" + short(own.track.percent));
      ["hide", "ghost"].forEach(function (key) {
        if (own[key] && own[key].length) out.push(key + "=" + own[key].map(encodeURIComponent).join(","));
      });
      return out.length ? "#" + out.join("&") : "";
    }

    // ---- places as WebGL has them, by columns

    function identity() {
      return [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
    }

    function shift(by) {
      var out = identity();
      out[12] = by[0]; out[13] = by[1]; out[14] = by[2];
      return out;
    }

    // `next` after `first`
    function then(first, next) {
      var out = new Array(16);
      for (var column = 0; column < 4; column++) {
        for (var row = 0; row < 4; row++) {
          var sum = 0;
          for (var k = 0; k < 4; k++) sum += next[k * 4 + row] * first[column * 4 + k];
          out[column * 4 + row] = sum;
        }
      }
      return out;
    }

    function pointAt(mat, p) {
      return [0, 1, 2].map(function (row) {
        return mat[row] * p[0] + mat[4 + row] * p[1] + mat[8 + row] * p[2] + mat[12 + row];
      });
    }

    // counterclockwise as seen from the tip of the axis
    function turn(through, axis, degrees) {
      var angle = degrees * Math.PI / 180;
      var c = Math.cos(angle), s = Math.sin(angle), t = 1 - c;
      var x = axis[0], y = axis[1], z = axis[2];
      var out = [
        t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0,
        t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0,
        t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0,
        0, 0, 0, 1
      ];
      var moved = pointAt(out, through);
      for (var i = 0; i < 3; i++) out[12 + i] = through[i] - moved[i];
      return out;
    }

    function scaled(v, by) {
      return [v[0] * by, v[1] * by, v[2] * by];
    }

    function unit(v) {
      return scaled(v, 1 / (Math.hypot(v[0], v[1], v[2]) || 1));
    }

    // between two places that lie close to each other: the middle goes straight, and the rest turns around it
    function between(one, other, share, middle) {
      var column = function (at) {
        return [0, 1, 2].map(function (i) {
          return one[at + i] + (other[at + i] - one[at + i]) * share;
        });
      };
      var x = unit(column(0)), y = column(4);
      var along = x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
      y = unit([y[0] - along * x[0], y[1] - along * x[1], y[2] - along * x[2]]);
      var z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
      var out = [x[0], x[1], x[2], 0, y[0], y[1], y[2], 0, z[0], z[1], z[2], 0, 0, 0, 0, 1];
      var from = pointAt(one, middle), to = pointAt(other, middle), here = pointAt(out, middle);
      for (var i = 0; i < 3; i++) out[12 + i] = from[i] + (to[i] - from[i]) * share - here[i];
      return out;
    }

    // ---- tracks

    // the end of the time of a track: 1 for a motion, and the count of its steps for an assembly
    function lengthOf(track) {
      return track.kind === "assembly" ? track.steps.length : 1;
    }

    // the time at which everything is where the assembled view has it, or null if a motion never gets there
    function homeOf(track) {
      if (track.kind === "assembly") return track.steps.length;
      // a drive that goes nowhere is always where it starts
      if (track.to === track.from) return track.from === 0 ? 0 : null;
      var share = -track.from / (track.to - track.from);
      return share >= 0 && share <= 1 ? share : null;
    }

    // where the drive of a motion is
    function driveAt(track, time) {
      return track.from + (track.to - track.from) * time;
    }

    function sameMatrix(a, b) {
      if (!a || !b || a.length !== b.length) return false;
      for (var i = 0; i < a.length; i++) {
        if (Math.abs(a[i] - b[i]) > 1e-5) return false;
      }
      return true;
    }

    // a drive that ends where every moving part began goes on, and any other one comes back
    function goesAround(track) {
      var turns = Math.abs(track.to - track.from) / 360;
      if (!(track.kind === "motion" && track.unit === "deg" && turns > 0 && Math.abs(turns - Math.round(turns)) < 1e-9)) {
        return false;
      }
      var start = placesAt(track, 0);
      var end = placesAt(track, 1);
      for (var part in start) {
        if (!sameMatrix(start[part], end[part])) return false;
      }
      return true;
    }

    function moverAt(mover, value) {
      if (mover.moves) {
        return mover.moves.reduce(function (sum, own) {
          var next = own.turn
            ? turn(own.turn.through, own.turn.axis, own.turn.ratio * value)
            : shift(scaled(own.slide.along, own.slide.ratio * value));
          return then(sum, next);
        }, identity());
      }
      var places = mover.path.places;
      if (places.length < 2) return places.length ? places[0].mat : identity();
      var isDown = places[places.length - 1].at < places[0].at;
      var next = 1;
      while (next < places.length - 1 && (isDown ? places[next].at > value : places[next].at < value)) next++;
      var one = places[next - 1], other = places[next];
      // two places at one value have nothing between them
      var span = other.at - one.at;
      var share = span === 0 ? 0 : clamp((value - one.at) / span, 0, 1);
      return between(one.mat, other.mat, share, mover.path.middle);
    }

    // how far a part of a step still has to go. Those that wait longer stand farther out along the same way, so that they show apart
    function leftAt(step, index, time) {
      var waits = Math.max(0, index - time);
      return step.distance * (clamp(index + 1 - time, 0, 1) + 0.6 * waits);
    }

    // the place of each part that a track moves, on top of the one that it has in the assembled view
    function placesAt(track, time) {
      var out = {};
      if (track.kind === "assembly") {
        track.steps.forEach(function (step, index) {
          var mat = shift(scaled(step.toward, -leftAt(step, index, time)));
          step.parts.forEach(function (part) { out[part] = mat; });
        });
      } else {
        track.movers.forEach(function (mover) {
          var mat = moverAt(mover, driveAt(track, time));
          mover.parts.forEach(function (part) { out[part] = mat; });
        });
      }
      return out;
    }

    // what a person reads beside the slider
    function toldAt(track, time) {
      if (track.kind === "assembly") {
        var count = track.steps.length;
        if (time >= count) return "Assembled";
        var index = Math.floor(time);
        return "Step " + (index + 1) + "/" + count + " · " + track.steps[index].name;
      }
      var value = Math.round(driveAt(track, time) * 10) / 10 + 0;
      return value + (track.unit === "deg" ? "°" : " mm");
    }

    // the time a little later, and which way it goes on. An assembly ends once all parts are in
    function advance(track, time, way, seconds) {
      var end = lengthOf(track);
      var next = time + way * seconds / (track.kind === "assembly" ? 1.4 : 4);
      if (track.kind === "assembly") {
        return next >= end ? { time: end, way: 1, ends: true } : { time: next, way: 1, ends: false };
      }
      if (goesAround(track)) return { time: next - Math.floor(next), way: 1, ends: false };
      if (next > 1) return { time: Math.max(0, 2 - next), way: -1, ends: false };
      if (next < 0) return { time: Math.min(1, -next), way: 1, ends: false };
      return { time: next, way: way, ends: false };
    }

    // the box around a box in another place
    function movedBounds(b, mat) {
      var out = [Infinity, Infinity, Infinity, -Infinity, -Infinity, -Infinity];
      for (var corner = 0; corner < 8; corner++) {
        var p = pointAt(mat, [b[corner & 1 ? 3 : 0], b[corner & 2 ? 4 : 1], b[corner & 4 ? 5 : 2]]);
        for (var i = 0; i < 3; i++) {
          out[i] = Math.min(out[i], p[i]);
          out[i + 3] = Math.max(out[i + 3], p[i]);
        }
      }
      return out;
    }

    // a direction as somebody has it who sees Z up, where Y is up instead
    function oriented(v, up) {
      return up === "y" ? [v[0], v[2], -v[1]] : v;
    }

    // ---- the camera and the box that it looks at

    // which way is right, up and back toward the eye. Yaw and pitch are in radians
    function basisOf(yaw, pitch, up) {
      var cp = Math.cos(pitch), sp = Math.sin(pitch), cy = Math.cos(yaw), sy = Math.sin(yaw);
      return {
        right: oriented([cy, sy, 0], up),
        up: oriented([-sp * sy, sp * cy, cp], up),
        back: oriented([cp * sy, -cp * cy, sp], up)
      };
    }

    function dot(a, b) {
      return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    }

    function cornersOf(b) {
      return [0, 1, 2, 3, 4, 5, 6, 7].map(function (corner) {
        return [b[corner & 1 ? 3 : 0], b[corner & 2 ? 4 : 1], b[corner & 4 ? 5 : 2]];
      });
    }

    function joined(boxes) {
      var out = [Infinity, Infinity, Infinity, -Infinity, -Infinity, -Infinity];
      boxes.forEach(function (b) {
        for (var i = 0; i < 3; i++) {
          out[i] = Math.min(out[i], b[i]);
          out[i + 3] = Math.max(out[i + 3], b[i + 3]);
        }
      });
      return out;
    }

    // the nearest place from which a box fits a view of these half widths, as tangents, with equal room on both sides
    function fitBox(b, basis, tanX, tanY, leastDist) {
      var middle = [0, 1, 2].map(function (i) { return (b[i] + b[i + 3]) / 2; });
      var corners = cornersOf(b).map(function (p) {
        var own = [p[0] - middle[0], p[1] - middle[1], p[2] - middle[2]];
        return [dot(own, basis.right), dot(own, basis.up), dot(own, basis.back)];
      });
      function most(reachOf) { return Math.max.apply(null, corners.map(reachOf)); }
      function distFor(axis, tan) {
        return (most(function (p) { return p[axis] + tan * p[2]; }) + most(function (p) { return -p[axis] + tan * p[2]; })) / (2 * tan);
      }
      var dist = Math.max(distFor(0, tanX), distFor(1, tanY), leastDist || 0);
      // how far aside the camera sees as much on one side as on the other
      function middleOf(axis) {
        var low = -most(function (p) { return -p[axis]; }), high = most(function (p) { return p[axis]; });
        for (var i = 0; i < 40; i++) {
          var at = (low + high) / 2;
          var over = most(function (p) { return (p[axis] - at) / (dist - p[2]); }) - most(function (p) { return (at - p[axis]) / (dist - p[2]); });
          if (over > 0) low = at; else high = at;
        }
        return (low + high) / 2;
      }
      var x = middleOf(0), y = middleOf(1);
      return {
        target: middle.map(function (own, i) { return own + basis.right[i] * x + basis.up[i] * y; }),
        dist: dist
      };
    }

    // a box as somebody has it who sees Z up: width along X, depth, and height
    function standing(b, up) {
      return up === "y" ? [b[0], -b[5], b[1], b[3], -b[2], b[4]] : b;
    }

    function sizeOf(b) {
      return [b[3] - b[0], b[4] - b[1], b[5] - b[2]];
    }

    // the turn from one angle to another, the short way around
    function turnTo(from, to) {
      var full = 2 * Math.PI;
      return to - from - full * Math.round((to - from) / full);
    }

    // ---- the model inside of another page of this viewer, or null if that page has none that this one can show

    function cutOut(text, start, end) {
      var from = text.indexOf(start);
      if (from < 0) return null;
      from += start.length;
      var to = text.indexOf(end, from);
      return to < 0 ? null : text.slice(from, to);
    }

    function readPage(html) {
      var data = cutOut(html, "\n  var DATA = ", ";\n"), bin = cutOut(html, "\n  var BIN_B64 = \"", "\";\n");
      if (data === null || bin === null) return null;
      try { data = JSON.parse(data); } catch (e) { return null; }
      var isWhole = data && Array.isArray(data.parts) && data.parts.length > 0 && Array.isArray(data.plates) &&
        Array.isArray(data.tracks) && Array.isArray(data.assembledBounds);
      return isWhole ? { data: data, bin: bin } : null;
    }

    // the edges of triangles that only one of them has, two corners for each. Corners along a crease are there twice, so these are
    // the edges that a person would draw
    function creases(corners) {
      var seen = {};
      for (var t = 0; t < corners.length; t += 3) {
        for (var i = 0; i < 3; i++) {
          var a = corners[t + i], b = corners[t + (i + 1) % 3];
          var key = a < b ? a * 65536 + b : b * 65536 + a;
          seen[key] = (seen[key] || 0) + 1;
        }
      }
      var out = [];
      for (var key2 in seen) {
        if (seen[key2] === 1) out.push(Math.floor(key2 / 65536), key2 % 65536);
      }
      return out;
    }

    function clampExplode(percent) {
      var n = Number(percent);
      return Number.isFinite(n) ? clamp(n, 0, 100) : 0;
    }

    // copy of hash state with a new explode percentage; 0 clears explode from the hash
    function withExplode(own, percent) {
      var next = {};
      for (var key in own) {
        if (Object.prototype.hasOwnProperty.call(own, key)) next[key] = own[key];
      }
      var clamped = clampExplode(percent);
      if (clamped > 0) next.explode = clamped;
      else delete next.explode;
      return next;
    }

    // copy of hash state returned to the assembled position: clears both explode and active track
    function reassembled(own) {
      var next = withExplode(own, 0);
      delete next.track;
      return next;
    }

    return {
      readHash: readHash, writeHash: writeHash,
      clampExplode: clampExplode, withExplode: withExplode, reassembled: reassembled,
      identity: identity, then: then, pointAt: pointAt, movedBounds: movedBounds, oriented: oriented,
      basisOf: basisOf, dot: dot, joined: joined, fitBox: fitBox, standing: standing, sizeOf: sizeOf, turnTo: turnTo,
      readPage: readPage,
      lengthOf: lengthOf, homeOf: homeOf, placesAt: placesAt, toldAt: toldAt, advance: advance,
      creases: creases
    };
  })();
