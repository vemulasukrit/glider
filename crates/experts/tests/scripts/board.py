# A small board, 50 x 30 mm: a plug, a resistor and a light, with four screw holes.
# Made twice, the second time with faults.
import os, sys
import pcbnew

mm = pcbnew.FromMM
library = os.path.join(sys.prefix, '..', 'share', 'kicad', 'footprints')
LEFT, TOP, WIDE, HIGH, R = 100, 80, 50, 30, 3

def at(x, y):
    return pcbnew.VECTOR2I(mm(x), mm(y))

def board(name, wrong):
    b = pcbnew.CreateEmptyBoard()
    right, low, k = LEFT + WIDE, TOP + HIGH, R * (1 - 2 ** -0.5)

    def edge(*points):
        s = pcbnew.PCB_SHAPE(b, pcbnew.SHAPE_T_SEGMENT if len(points) == 2 else pcbnew.SHAPE_T_ARC)
        if len(points) == 2:
            s.SetStart(at(*points[0]))
            s.SetEnd(at(*points[1]))
        else:
            s.SetArcGeometry(*(at(*p) for p in points))
        s.SetLayer(pcbnew.Edge_Cuts)
        s.SetWidth(mm(0.1))
        b.Add(s)

    edge((LEFT + R, TOP), (right - R, TOP))
    edge((right - R, TOP), (right - k, TOP + k), (right, TOP + R))
    edge((right, TOP + R), (right, low - R))
    edge((right, low - R), (right - k, low - k), (right - R, low))
    edge((right - R, low), (LEFT + R, low))
    edge((LEFT + R, low), (LEFT + k, low - k), (LEFT, low - R))
    edge((LEFT, low - R), (LEFT, TOP + R))
    edge((LEFT, TOP + R), (LEFT + k, TOP + k), (LEFT + R, TOP))

    nets = {n: pcbnew.NETINFO_ITEM(b, n) for n in ('VIN', 'LED', 'GND')}
    for net in nets.values():
        b.Add(net)

    def part(folder, kind, ref, x, y, pads=()):
        f = pcbnew.FootprintLoad(os.path.join(library, folder + '.pretty'), kind)
        if f is None:
            raise RuntimeError(f'There is no footprint {kind} in {library}')
        f.SetReference(ref)
        f.SetPosition(at(x, y))
        f.Reference().SetVisible(bool(pads))
        b.Add(f)
        found = {p.GetNumber(): p for p in f.Pads()}
        for number, net in dict(pads).items():
            found[number].SetNet(nets[net])
        return {number: pad.GetPosition() for number, pad in found.items()}

    plug = part('Connector_PinHeader_2.54mm', 'PinHeader_1x02_P2.54mm_Vertical', 'J1', 112, 93, {'1': 'VIN', '2': 'GND'})
    resistor = part('Resistor_SMD', 'R_0805_2012Metric', 'R1', 122, 93, {'1': 'VIN', '2': 'LED'})
    light = part('LED_SMD', 'LED_0805_2012Metric', 'D1', 132, 93, {'1': 'GND', '2': 'LED'})
    for i, (x, y) in enumerate([(4, 4), (46, 4), (4, 26), (46, 26 - (0.5 if wrong else 0))]):
        part('MountingHole', 'MountingHole_3.2mm_M3', f'H{i + 1}', LEFT + x, TOP + y)

    def track(net, layer, *points):
        for a, z in zip(points, points[1:]):
            t = pcbnew.PCB_TRACK(b)
            t.SetStart(a)
            t.SetEnd(z)
            t.SetWidth(mm(0.4))
            t.SetLayer(layer)
            t.SetNet(nets[net])
            b.Add(t)

    def near(p, dx, dy):
        return pcbnew.VECTOR2I(p.x + mm(dx), p.y + mm(dy))

    if not wrong:
        track('VIN', pcbnew.F_Cu, plug['1'], resistor['1'])
    # The faulty one runs straight through the other pad of the light.
    detour = 0 if wrong else -3
    track('LED', pcbnew.F_Cu, resistor['2'], near(resistor['2'], 1, detour), near(light['2'], 0, detour), light['2'])
    down = near(light['1'], 0, 3)
    track('GND', pcbnew.F_Cu, light['1'], down)
    via = pcbnew.PCB_VIA(b)
    via.SetPosition(down)
    via.SetDrill(mm(0.4))
    via.SetWidth(mm(0.8))
    via.SetNet(nets['GND'])
    b.Add(via)
    track('GND', pcbnew.B_Cu, down, pcbnew.VECTOR2I(plug['2'].x, down.y), plug['2'])
    if not b.Save(name + '.kicad_pcb'):
        raise RuntimeError('The board was not saved')
    print(name, 'is ready')

board('right', False)
board('wrong', True)
