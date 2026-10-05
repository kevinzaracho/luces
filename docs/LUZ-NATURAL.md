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

### 1. Posición del sol — `server/src/model/solar.rs`

Algoritmo NOAA (Solar Calculator). Devuelve elevación (aparente y geométrica), azimut,
declinación y ecuación del tiempo; y por bisección, orto, ocaso, los tres crepúsculos y las
horas doradas.

Detalle que importa: los umbrales estándar (−0.833° para el orto/ocaso, −6/−12/−18° para los
crepúsculos) ya llevan la refracción incorporada, así que se aplican a la elevación
**geométrica**. Aplicar además la corrección de refracción alarga el día unos 2,4 minutos.
Validado contra Open-Meteo para estas coordenadas: el largo del día coincide dentro de 15 s.

### 2. Cuánta luz hay afuera — `clear_sky_illuminance`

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
(∝ sen h). Por eso un atardecer entra dorado y no azul. `window_cct()` calcula esa mezcla con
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
- **Cualquier cambio manual corta el modo**, igual que el modo fiesta. Prender o apagar no: eso
  sigue siendo "que se ajuste sola".
- **No prende luces.** El modo ajusta las que están prendidas; una apagada (desde antes o porque
  la apagaron por fuera: Google Home, la app, la tecla) queda apagada.
- **Una luz que se prende se suma al instante.** Apenas el foco avisa que lo prendieron (o que
  volvió de un corte de la llave) toma el color del cielo con un fundido de 1,5 s, sin esperar
  la próxima vuelta del cálculo. De noche con "apagar", si la prendés a mano se respeta.
- **Sobrevive a un reinicio del server**: si estaba activo, se retoma solo al arrancar.

## Precisión y límites

- Iluminancia: 0,15 % contra la tabla de referencia. Temperatura de color global: 0,00 %.
- Orto/ocaso: el largo del día coincide con Open-Meteo dentro de 15 s; el instante absoluto
  puede diferir hasta ~1,5 min (la fuente redondea al minuto).
- El modelo no considera la altura del observador, montañas que tapen el horizonte, ni la luna
  (que abajo de −9° de sol puede aportar más que el sol).
- El pronóstico de nubes es eso, un pronóstico. Un sensor de luz real sería mejor.

## Medido en los focos reales (2026-08-25)

Los focos son **Gadnic RGB9 / LAMPRGB1** (9 W, E27, Tuya `wvpy9j8l5tl6wori`), o sea un
genérico chino re-marcado. Se midió con la webcam de la MacBook, con el cuarto a oscuras
(la cámara veía negro puro con las luces apagadas, así que sólo medía la luz de los focos).

La cámara corrige sola el eje cálido↔frío, así que **no sirve para medir kelvin absolutos**;
pero no corrige el eje verde↔magenta, que es justo donde estaba el problema. Índice usado:
`G / ((R+B)/2)` — 1.0 es neutro, por debajo de 0.93 es violeta/magenta.

| Lo que se le pidió | Luma | G/((R+B)/2) | |
|---|---|---|---|
| Blanco 6500 K al 100 % | 124.8 | 1.021 | neutro |
| Blanco 2700 K al 100 % | 113.4 | 1.000 | neutro |
| Blanco 6500 K al 21 % | 87.4 | 1.018 | neutro |
| **Color, celeste pálido (h217 s3.7 % v21 %)** | **6.6** | **0.711** | **violeta** |
| Color, azul (h217 s37 % v21 %) | 5.0 | 0.454 | violeta |
| Color, naranja (h30 s86 % v21 %) | 2.2 | 0.998 | neutro pero muy oscuro |
| Color, saturación 0 % al 100 % | 92.4 | 0.865 | tira a magenta igual |

Dos conclusiones, las dos con consecuencias en el código:

1. **El modo color de estos focos tiene déficit de verde.** Incluso pidiéndole saturación 0
   (o sea blanco) el índice da 0.865. Cuanto más tenue y menos saturado el pedido, peor:
   el PWM de los canales rojo y verde se corta antes que el del azul y el resultado vira a
   violeta. Ese fue exactamente el bug que se vio en la hora azul.
2. **El modo color ilumina muchísimo menos.** Al mismo nivel nominal del 21 %, el canal
   blanco dio luma 87 y el modo color 6,6: **13 veces menos luz**. A fondo, un naranja puro
   dio 23,7 contra 124,8 del blanco. Y la cámara ajusta la exposición sola, así que la
   diferencia real es todavía mayor.

Por eso el modo color quedó **desactivado por defecto** y, aun activándolo, sólo se usa si el
color tiene saturación ≥ 0.35 y hay ≥ 20 % de brillo. Todo lo demás se resuelve en el canal
blanco, que es donde estos focos son luminosos y neutros.

*(La curva de atenuación del canal blanco no se pudo medir: la exposición automática de la
cámara la aplana. Haría falta un luxómetro.)*

## Por qué pasa eso: el driver del foco

Las mediciones de arriba tienen una explicación de hardware, y encaja perfecto.

Estos focos RGBCW baratos llevan un driver LED de **5 canales** (familia SM2135 / SM2235 /
SM2335 / BP1658CJ / BP5758D). Los cinco canales son **R, G, B, blanco frío y blanco cálido**,
y están divididos en dos grupos: RGB por un lado, los dos blancos por el otro.

**Los dos grupos no pueden encenderse al mismo tiempo.** En el SM2135E es una restricción de
silicio: el bit alto del registro `0xC1` elige qué grupo sale, y el datasheet lo dice sin
vueltas — los dos grupos «funcionan de forma alternada bajo control del MCU, no pueden
funcionar simultáneamente». En los otros chips del grupo sí existe un modo de 5 canales, pero
el firmware de Tuya igual los trata como excluyentes, y con razón: son drivers lineales de
alta tensión donde las corrientes se suman. El datasheet del SM2135 calcula que un foco de 8 W
a 250 V tiene un presupuesto total de ~30 mA — con R+G+B a la vez ya se pasa al doble.

De ahí salen las tres cosas que se midieron:

1. **En modo color los LEDs blancos están apagados del todo.** No es que aporten menos: no
   aportan nada. Toda la luz sale de los chips R, G y B, que sin fósforo rinden mucho menos
   lumen por miliamperio y encima tienen un techo de corriente más bajo (45 mA contra 60 mA
   del grupo blanco en el SM2135). Por eso el modo color dio 13 veces menos luz.
2. **Un "blanco" pedido en modo color se arma mezclando R+G+B**, sin poder tocar los LEDs
   blancos. Esa mezcla tiene déficit de verde: por eso incluso con saturación 0 el índice dio
   0.865 en vez de 1.0.
3. **El violeta con brillo bajo** es esa misma mezcla llevada al extremo: al bajar el PWM, los
   canales rojo y verde se cortan antes que el azul y queda magenta.

Conclusión práctica: para **iluminar**, en estos focos hay un solo camino bueno, el canal
blanco (2700–6500 K), que es donde están los LEDs con fósforo, la corriente más alta y el
color neutro. El modo color es para efectos —el modo fiesta— no para ver.

*(Si alguna vez se quisieran los dos grupos juntos: hay que flashear OpenBeken, que escribe
los 5 canales, y bajar las corrientes por grupo para no exceder el presupuesto térmico. Con un
SM2135E no hay firmware que lo logre. No vale la pena para este proyecto.)*
