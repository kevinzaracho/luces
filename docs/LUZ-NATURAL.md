# Luz natural: cómo funciona

El modo hace que las lámparas imiten la luz de afuera. Todo el cálculo es local salvo el
pronóstico del clima, que se le pide a Open-Meteo (sin API key, datos CC-BY).

## El camino del cálculo

```
hora + coordenadas ──► posición del sol (elevación, azimut)
                              │
pronóstico del clima ──► nubosidad efectiva
                              │
                              ▼
              iluminancia afuera (lux) + temperatura de color (K)
                              │
                              ▼
                brillo % + modo blanco/color de la lámpara
```

### 1. Posición del sol — `shared/solar.ts`

Algoritmo NOAA (Solar Calculator). Devuelve elevación (aparente y geométrica), azimut,
declinación y ecuación del tiempo; y por bisección, orto, ocaso, los tres crepúsculos y las
horas doradas.

Detalle que importa: los umbrales estándar (−0.833° para el orto/ocaso, −6/−12/−18° para los
crepúsculos) ya llevan la refracción incorporada, así que se aplican a la elevación
**geométrica**. Aplicar además la corrección de refracción alarga el día unos 2,4 minutos.
Validado contra Open-Meteo para estas coordenadas: el largo del día coincide dentro de 15 s.

### 2. Cuánta luz hay afuera — `clearSkyIlluminance`

Modelo **ATMOS** de Janiczek & DeYoung (1987), *USNO Circular 171*: una sola expresión
continua desde el cenit hasta el crepúsculo astronómico que además separa el haz solar
directo de la luz difusa del cielo. Reproduce la tabla de referencia con **0,15 % de error**:
123.789 lux con el sol en el cenit, 757 lux en el horizonte, 2,99 lux al terminar el
crepúsculo civil, y un piso de 0,0005 lux de luz de estrellas.

### 3. De qué color es esa luz

Acá está lo contraintuitivo, y es lo que más cambia el resultado:

- El **haz directo** del sol se enrojece al bajar: ~5560 K en el cenit, ~2080 K con el sol a 2°.
- Pero la **luz global** (sol + cielo sobre una superficie horizontal) se vuelve más **AZUL** al
  atardecer, no más cálida: cerca del horizonte el haz llega rasante y casi toda la luz que
  queda es cielo difuso, que es muy azul (~11.900 K en el horizonte).
  Peyvandi et al., *JOSA A* 33(6):1049 (2016).

Adentro de una casa la respuesta está en el medio, y por una razón geométrica: una **ventana
vertical** recibe el haz casi de frente (∝ cos h) mientras que el piso lo recibe rasante
(∝ sen h). Por eso un atardecer entra dorado y no azul. `windowCct()` calcula esa mezcla con
las iluminancias reales sobre un plano vertical, y el ajuste **"sol directo"** interpola entre
la luz global (nada de sol directo) y la de la ventana (ventana de cara al sol).

Resultado: lo más cálido del día no es en el horizonte sino con el sol a ~2° (≈2840 K), que es
exactamente el golden hour real. Debajo del horizonte el haz vale 0 y converge solo al azul.

Las interpolaciones de temperatura de color se hacen en **mired** (10⁶/K), la escala
perceptualmente uniforme.

### 4. Nubes

- **Iluminancia**: Kasten & Czeplak (1980), `G/G_despejado = 1 − 0.75·c^3.4`, con un +7 % porque
  la relación está medida sobre irradiancia y la eficacia luminosa sube con cielo cubierto.
  Cielo tapado deja pasar ~27 %; hay una opción de "nubes espesas" que baja a ~11 %.
- **Color**: el cielo cubierto ronda los **6500 K** y es casi independiente de la altura del sol
  (Lee & Hernández-Andrés, *Appl. Opt.* 44(27):5712, 2005). O sea: un atardecer muy nublado no se
  pone dorado, sólo se oscurece. El peso va al cuadrado de la nubosidad porque el disco solar
  manda mientras no esté tapado del todo.
- **De dónde sale la nubosidad**: se prefiere la **radiación pronosticada** (`shortwave_radiation`)
  sobre el porcentaje de nubes, porque ya integra qué tan espesas están; se invierte
  Kasten-Czeplak para obtener la fracción equivalente. Con el sol bajo esa señal se vuelve
  ruidosa, así que se desvanece hacia el porcentaje en vez de cambiar de golpe.

### 5. De lux a la lámpara

El brillo se mapea **logarítmicamente** (Weber-Fechner): el ojo se re-adapta a lo largo de las
seis décadas que separan la noche del mediodía, así que el logaritmo es la escala pareja. Sólo
se usan las ~3 décadas centrales (10 a 10.000 lux): una lámpara no puede competir con 100.000 lux,
y estirar el rango desperdiciaría media escala en diferencias que no puede expresar.

El canal blanco de estas lámparas cubre 2700–6500 K. Fuera de eso se usa **modo color**: por
debajo, el naranja del amanecer (locus de Planck); por encima, el azul pálido de la hora azul
(locus de luz de día). Se puede desactivar.

### 6. La noche

Afuera no hay luz, así que "imitar" literalmente sería apagar. Hay tres comportamientos:
**cálido** (un resplandor tenue de 2000 K, el default), **fiel** (sigue al cielo: queda azulado y
tenue) y **apagar**. La entrada a la noche es una **rampa** sobre el logaritmo de la iluminancia,
no un salto: un corte seco al cruzar un umbral es el defecto más reportado en las
implementaciones existentes de este tipo de modo.

## Decisiones que vale la pena conocer

- **La nubosidad enfría el color, no lo calienta.** Es lo que pasa afuera. Casi todas las
  implementaciones parecidas hacen lo contrario (calientan la luz con mal tiempo, por confort
  perceptual). Si preferís eso, se logra con "sol directo: mucho" y nubes desactivadas.
- **Nadie más usa el clima.** Se revisaron Adaptive Lighting, Circadian Lighting, Redshift, f.lux
  y Philips Hue: todos derivan el color sólo de la hora o de la altura del sol. Los pedidos de
  incorporar nubosidad quedaron cerrados por fuera de alcance.
- **No se repiten órdenes que no cambian nada** (umbrales de 20 K y 0,8 %), la transición siempre
  es más corta que el intervalo, y se apunta a dónde va a estar el sol a mitad del fundido.
- **Cualquier cambio manual corta el modo**, igual que el modo fiesta.

## Precisión y límites

- Iluminancia: 0,15 % contra la tabla de referencia. Temperatura de color global: 0,00 %.
- Orto/ocaso: el largo del día coincide con Open-Meteo dentro de 15 s; el instante absoluto
  puede diferir hasta ~1,5 min (la fuente redondea al minuto).
- El modelo no considera la altura del observador, montañas que tapen el horizonte, ni la luna
  (que abajo de −9° de sol puede aportar más que el sol).
- El pronóstico de nubes es eso, un pronóstico. Un sensor de luz real sería mejor.
